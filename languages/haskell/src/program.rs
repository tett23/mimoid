//! Whole-program type checking: user modules plus the embedded base library (ADR 0049).
//!
//! The modules a program imports are loaded from the user's inputs or from the base
//! library under `languages/haskell/lib/`, which is embedded in the binary. Modules are
//! inferred in import order, so that each one is checked against the interfaces of the
//! modules it imports.

use crate::infer::TypeInfo;
use crate::infer::{ModSrc, Program, imports_of, infer_module};
use crate::lower::{clean_hs_sym, parse_module};
use crate::types::{Assoc, standard_fixities};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The base library: module name and source.
pub const BASE_LIBRARY: &[(&str, &str)] = &[
    ("Prelude", include_str!("../lib/Prelude.hs")),
    (
        "Control.Exception",
        include_str!("../lib/Control/Exception.hs"),
    ),
    ("Control.Monad", include_str!("../lib/Control/Monad.hs")),
    (
        "Control.Monad.State.Strict",
        include_str!("../lib/Control/Monad/State/Strict.hs"),
    ),
    ("Data.Bits", include_str!("../lib/Data/Bits.hs")),
    ("Data.Char", include_str!("../lib/Data/Char.hs")),
    ("Data.IORef", include_str!("../lib/Data/IORef.hs")),
    ("Data.Map.Strict", include_str!("../lib/Data/Map/Strict.hs")),
    ("Data.Set", include_str!("../lib/Data/Set.hs")),
];

struct Loaded {
    name: String,
    stem: String,
    root: CstNode,
    is_lib: bool,
}

fn module_name(root: &CstNode, stem: &str) -> String {
    root.child_rule("ModId")
        .map(|m| m.collect_text().trim().to_owned())
        .unwrap_or_else(|| {
            if stem.is_empty() {
                "Main".to_owned()
            } else {
                "Main".to_owned()
            }
        })
}

fn has_pragma(src: &str, ext: &str) -> bool {
    src.lines()
        .take_while(|l| {
            let t = l.trim();
            t.is_empty() || t.starts_with("{-#") || t.starts_with("--")
        })
        .any(|l| l.contains("LANGUAGE") && l.contains(ext))
}

/// Type-checks the user sources with the base library modules they import, in import
/// order, and returns the inference results of each module.
pub fn check_program(files: &[(PathBuf, String)]) -> Result<Vec<(String, TypeInfo)>, String> {
    let mut loaded: Vec<Loaded> = Vec::new();
    let mut ext: BTreeMap<String, bool> = BTreeMap::new();
    for (path, src) in files {
        let root = parse_module(src)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Main")
            .to_owned();
        let name = module_name(&root, &stem);
        if loaded.iter().any(|l| l.name == name) {
            return Err(format!("module '{name}' is given twice"));
        }
        ext.insert(name.clone(), has_pragma(src, "OverloadedStrings"));
        loaded.push(Loaded {
            name,
            stem,
            root,
            is_lib: false,
        });
    }
    // Load imported library modules.
    let mut queue: Vec<String> = loaded.iter().flat_map(|l| imports_of(&l.root)).collect();
    if ext.values().any(|b| *b) {
        queue.push("Data.String".to_owned());
    }
    while let Some(m) = queue.pop() {
        if loaded.iter().any(|l| l.name == m) {
            continue;
        }
        let (_, src) = BASE_LIBRARY
            .iter()
            .find(|(n, _)| *n == m)
            .ok_or_else(|| format!("unknown module '{m}'"))?;
        let root = parse_module(src).map_err(|e| format!("in the base library module {m}: {e}"))?;
        ext.insert(m.clone(), has_pragma(src, "OverloadedStrings"));
        queue.extend(imports_of(&root));
        loaded.push(Loaded {
            name: m.clone(),
            stem: m.clone(),
            root,
            is_lib: true,
        });
    }
    let order = topo_order(&loaded)?;
    let mut prog = Program {
        fixities: standard_fixities(),
        ..Program::default()
    };
    for l in &loaded {
        collect_fixities(&l.root, &mut prog.fixities);
    }
    let mut mods = Vec::new();
    for i in order {
        let l = &loaded[i];
        let sym = clean_hs_sym(if l.root.child_rule("ModId").is_some() {
            &l.name
        } else {
            &l.stem
        });
        let root = crate::derive::derived_instances(&l.root)?;
        let m = ModSrc {
            name: l.name.clone(),
            sym: sym.clone(),
            root: &root,
            is_lib: l.is_lib,
            overloaded_strings: ext.get(&l.name).copied().unwrap_or(false),
        };
        let ti = infer_module(&mut prog, &m).map_err(|e| {
            if l.is_lib {
                format!("in the base library module {}: {e}", l.name)
            } else {
                e
            }
        })?;
        mods.push((l.name.clone(), ti));
    }
    Ok(mods)
}

fn topo_order(loaded: &[Loaded]) -> Result<Vec<usize>, String> {
    let index: BTreeMap<&str, usize> = loaded
        .iter()
        .enumerate()
        .map(|(i, l)| (l.name.as_str(), i))
        .collect();
    let mut done = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut out = Vec::new();
    fn visit(
        i: usize,
        loaded: &[Loaded],
        index: &BTreeMap<&str, usize>,
        done: &mut BTreeSet<usize>,
        visiting: &mut BTreeSet<usize>,
        out: &mut Vec<usize>,
    ) -> Result<(), String> {
        if done.contains(&i) {
            return Ok(());
        }
        if !visiting.insert(i) {
            return Err(format!("import cycle through module '{}'", loaded[i].name));
        }
        for m in imports_of(&loaded[i].root) {
            let j = *index
                .get(m.as_str())
                .ok_or_else(|| format!("unknown module '{m}'"))?;
            visit(j, loaded, index, done, visiting, out)?;
        }
        visiting.remove(&i);
        done.insert(i);
        out.push(i);
        Ok(())
    }
    for i in 0..loaded.len() {
        visit(i, loaded, &index, &mut done, &mut visiting, &mut out)?;
    }
    Ok(out)
}

fn collect_fixities(root: &CstNode, fix: &mut crate::types::Fixities) {
    for td in crate::infer::top_decls(root) {
        let Some(fd) = td.child_rule("FixDecl") else {
            continue;
        };
        let assoc = if fd.has_token("infixl") {
            Assoc::Left
        } else if fd.has_token("infixr") {
            Assoc::Right
        } else {
            Assoc::Non
        };
        let prec: u8 = fd
            .child_rule("IntLit")
            .and_then(|i| i.collect_text().trim().parse().ok())
            .unwrap_or(9);
        let ops = fd
            .child_rules("Operator")
            .into_iter()
            .chain(fd.child_rules("VarId"))
            .map(|o| o.collect_text().trim().to_owned());
        for o in ops {
            fix.insert(o, (prec, assoc));
        }
    }
}

/// Type-checks the user sources together, then lowers each of them (the first is the
/// entry) into the modules to link.
pub fn compile_program(
    files: &[(PathBuf, String)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    check_program(files)?;
    files
        .iter()
        .enumerate()
        .map(|(idx, (p, src))| crate::lower::lower_untyped(p, src, idx == 0))
        .collect()
}
