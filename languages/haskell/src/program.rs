//! Whole-program type checking: user modules plus the embedded base library (ADR 0049).
//!
//! The modules a program imports are loaded from the user's inputs or from the base
//! library under `languages/haskell/lib/`, which is embedded in the binary. Modules are
//! inferred in import order, so that each one is checked against the interfaces of the
//! modules it imports.

use crate::infer::TypeInfo;
use crate::infer::{ModSrc, Program, imports_of, infer_module};
use crate::lower::{clean_hs_sym, parse_module, parse_module_with_path};
use crate::types::{Assoc, standard_fixities};
use mimoid_lang_common::cli::{SourceText, ToSourceText, with_compile_stack, with_source_path};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The base library: module name and source.
pub const BASE_LIBRARY: &[(&str, &str)] = &[
    ("Prelude", include_str!("../lib/Prelude.hs")),
    (
        "Control.Applicative",
        include_str!("../lib/Control/Applicative.hs"),
    ),
    ("Control.Arrow", include_str!("../lib/Control/Arrow.hs")),
    (
        "Control.Exception",
        include_str!("../lib/Control/Exception.hs"),
    ),
    ("Control.Monad", include_str!("../lib/Control/Monad.hs")),
    (
        "Control.Monad.Fail",
        include_str!("../lib/Control/Monad/Fail.hs"),
    ),
    (
        "Control.Monad.IO.Class",
        include_str!("../lib/Control/Monad/IO/Class.hs"),
    ),
    (
        "Control.Monad.ST",
        include_str!("../lib/Control/Monad/ST.hs"),
    ),
    (
        "Control.Monad.ST.Unsafe",
        include_str!("../lib/Control/Monad/ST/Unsafe.hs"),
    ),
    (
        "Control.Monad.State.Strict",
        include_str!("../lib/Control/Monad/State/Strict.hs"),
    ),
    (
        "Data.Array.Unboxed",
        include_str!("../lib/Data/Array/Unboxed.hs"),
    ),
    ("Data.Bifunctor", include_str!("../lib/Data/Bifunctor.hs")),
    ("Data.Bits", include_str!("../lib/Data/Bits.hs")),
    ("Data.ByteString", include_str!("../lib/Data/ByteString.hs")),
    (
        "Data.ByteString.Builder",
        include_str!("../lib/Data/ByteString/Builder.hs"),
    ),
    (
        "Data.ByteString.Internal",
        include_str!("../lib/Data/ByteString/Internal.hs"),
    ),
    (
        "Data.ByteString.Lazy",
        include_str!("../lib/Data/ByteString/Lazy.hs"),
    ),
    ("Data.Char", include_str!("../lib/Data/Char.hs")),
    ("Data.Coerce", include_str!("../lib/Data/Coerce.hs")),
    ("Data.Either", include_str!("../lib/Data/Either.hs")),
    ("Data.Foldable", include_str!("../lib/Data/Foldable.hs")),
    ("Data.Function", include_str!("../lib/Data/Function.hs")),
    ("Data.Functor", include_str!("../lib/Data/Functor.hs")),
    (
        "Data.Functor.Identity",
        include_str!("../lib/Data/Functor/Identity.hs"),
    ),
    ("Data.IORef", include_str!("../lib/Data/IORef.hs")),
    ("Data.Int", include_str!("../lib/Data/Int.hs")),
    (
        "Data.IntMap.Strict",
        include_str!("../lib/Data/IntMap/Strict.hs"),
    ),
    ("Data.IntSet", include_str!("../lib/Data/IntSet.hs")),
    ("Data.Ix", include_str!("../lib/Data/Ix.hs")),
    ("Data.Kind", include_str!("../lib/Data/Kind.hs")),
    ("Data.List", include_str!("../lib/Data/List.hs")),
    (
        "Data.Map.Internal",
        include_str!("../lib/Data/Map/Internal.hs"),
    ),
    ("Data.Map.Strict", include_str!("../lib/Data/Map/Strict.hs")),
    ("Data.Maybe", include_str!("../lib/Data/Maybe.hs")),
    ("Data.Monoid", include_str!("../lib/Data/Monoid.hs")),
    ("Data.Ord", include_str!("../lib/Data/Ord.hs")),
    ("Data.Proxy", include_str!("../lib/Data/Proxy.hs")),
    ("Data.STRef", include_str!("../lib/Data/STRef.hs")),
    ("Data.Semigroup", include_str!("../lib/Data/Semigroup.hs")),
    ("Data.Set", include_str!("../lib/Data/Set.hs")),
    (
        "Data.Set.Internal",
        include_str!("../lib/Data/Set/Internal.hs"),
    ),
    ("Data.String", include_str!("../lib/Data/String.hs")),
    ("Data.Text", include_str!("../lib/Data/Text.hs")),
    ("Data.Text.Array", include_str!("../lib/Data/Text/Array.hs")),
    (
        "Data.Text.Encoding",
        include_str!("../lib/Data/Text/Encoding.hs"),
    ),
    (
        "Data.Text.Encoding.Error",
        include_str!("../lib/Data/Text/Encoding/Error.hs"),
    ),
    (
        "Data.Text.Internal",
        include_str!("../lib/Data/Text/Internal.hs"),
    ),
    ("Data.Text.Lazy", include_str!("../lib/Data/Text/Lazy.hs")),
    (
        "Data.Text.Lazy.Builder",
        include_str!("../lib/Data/Text/Lazy/Builder.hs"),
    ),
    (
        "Data.Text.Unsafe",
        include_str!("../lib/Data/Text/Unsafe.hs"),
    ),
    (
        "Data.Traversable",
        include_str!("../lib/Data/Traversable.hs"),
    ),
    ("Data.Tuple", include_str!("../lib/Data/Tuple.hs")),
    ("Data.Void", include_str!("../lib/Data/Void.hs")),
    ("Data.Word", include_str!("../lib/Data/Word.hs")),
    ("GHC.Exts", include_str!("../lib/GHC/Exts.hs")),
    ("GHC.Stack", include_str!("../lib/GHC/Stack.hs")),
    ("Numeric", include_str!("../lib/Numeric.hs")),
    ("System.IO", include_str!("../lib/System/IO.hs")),
    (
        "System.IO.Unsafe",
        include_str!("../lib/System/IO/Unsafe.hs"),
    ),
    ("Unsafe.Coerce", include_str!("../lib/Unsafe/Coerce.hs")),
];

struct Loaded {
    name: String,
    stem: String,
    root: CstNode,
    is_lib: bool,
}

fn module_name(root: &CstNode) -> String {
    root.child_rule("ModId")
        .map_or_else(|| "Main".to_owned(), |m| m.collect_text().trim().to_owned())
}

fn has_pragma(src: &str, ext: &str) -> bool {
    src.lines()
        .take_while(|l| {
            let t = l.trim();
            t.is_empty() || t.starts_with("{-#") || t.starts_with("--")
        })
        .any(|l| l.contains("LANGUAGE") && l.contains(ext))
}

/// A module after type inference: the CST with its derived instances, and what
/// inference recorded on it.
pub struct Analyzed {
    pub name: String,
    pub sym: String,
    pub is_lib: bool,
    pub is_entry: bool,
    pub root: CstNode,
    pub info: TypeInfo,
}

/// Type-checks the user sources with the base library modules they import, in import
/// order, and returns the inference results of each module.
pub fn check_program<I: ToSourceText>(files: &[I]) -> Result<Vec<(String, TypeInfo)>, String> {
    let (_, mods) = analyze_program(files)?;
    Ok(mods.into_iter().map(|m| (m.name, m.info)).collect())
}

/// Type-checks the program and keeps what the lowering needs: the program-wide
/// declarations and the modules in import order.
pub fn analyze_program<I: ToSourceText>(files: &[I]) -> Result<(Program, Vec<Analyzed>), String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    analyze_sources(&sources)
}

fn analyze_sources(files: &[SourceText]) -> Result<(Program, Vec<Analyzed>), String> {
    let mut loaded: Vec<Loaded> = Vec::new();
    let mut ext: BTreeMap<String, bool> = BTreeMap::new();
    for src in files {
        let root = parse_module_with_path(&src.text, Some(&src.path))
            .map_err(|e| with_source_path(&src.path, &e))?;
        crate::lower::check_reserved_names(&root).map_err(|e| with_source_path(&src.path, &e))?;
        let stem = src
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Main")
            .to_owned();
        let name = module_name(&root);
        if loaded.iter().any(|l| l.name == name) {
            return Err(format!("module '{name}' is given twice"));
        }
        ext.insert(name.clone(), has_pragma(&src.text, "OverloadedStrings"));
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
        mods.push(Analyzed {
            name: l.name.clone(),
            sym,
            is_lib: l.is_lib,
            is_entry: i == 0,
            root,
            info: ti,
        });
    }
    Ok((prog, mods))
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

/// Type-checks the user sources together with the base library modules they import,
/// then lowers the whole program, directed by the inferred types, into one module whose
/// entry is the first source's `main`. Parsing and lowering run on a thread with a large
/// stack (ADR 0059).
pub fn compile_program<I: ToSourceText>(
    files: &[I],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| compile_sources(&sources))
}

fn compile_sources(
    files: &[SourceText],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let (prog, mods) = analyze_sources(files)?;
    let lms: Vec<crate::lower::LowerModule> = mods
        .iter()
        .map(|m| crate::lower::LowerModule {
            name: &m.name,
            sym: &m.sym,
            is_lib: m.is_lib,
            is_entry: m.is_entry,
            root: &m.root,
            info: &m.info,
        })
        .collect();
    Ok(vec![crate::lower::lower_program(&prog, &lms)?])
}
