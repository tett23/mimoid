//! The order in which the files of a program run their top level (ADR 0285).

use crate::exit;
use crate::lower::{builtin_ctors, for_each_ref_mut, struct_of};
use mimoid::frontend_ir::{CafDecl, FrontendCoreModule, FrontendExpr, FrontendFunc};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::ir::{app, int, let_in, make_module, simple_fn, unit};
use mimoid_lang_common::names::{ModulePath, NameEnv, derived_symbol, generated_symbol};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The function a file lowers its top level to. [`add_init`] takes it out of the module.
pub(crate) const FILE_INIT: &str = "file_init";

/// The library functions that run the functions given to `at_exit`, and that take them.
pub(crate) const DO_AT_EXIT: &str = "Stdlib__do_at_exit";
pub(crate) const AT_EXIT: &str = "Stdlib__at_exit";

/// The longest sequence of calls in one function: each call takes a local variable.
const CALLS_MAX: usize = 100;

/// The other inputs that the file `me` names, without the names that mean a module or a functor
/// parameter that the file declares.
pub(crate) fn used_inputs(cst: &CstNode, me: &ModulePath, env: &NameEnv) -> Vec<String> {
    let mut uses = Uses {
        is_input: &|m| {
            let path = ModulePath(vec![m.to_owned()]);
            path != *me && env.has_module(&path)
        },
        declared: Vec::new(),
        found: BTreeSet::new(),
    };
    uses.walk(cst);
    uses.found.into_iter().collect()
}

struct Uses<'a> {
    is_input: &'a dyn Fn(&str) -> bool,
    /// The modules declared around the node being read.
    declared: Vec<String>,
    found: BTreeSet<String>,
}

impl Uses<'_> {
    /// Read a path: its first component is the module that the scope resolves.
    fn path(&mut self, text: &str) {
        let head: String = text
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '\''))
            .collect();
        if !self.declared.contains(&head) && (self.is_input)(&head) {
            self.found.insert(head);
        }
    }

    fn declare(&mut self, node: &CstNode) {
        if let Some(name) = node.child_rule("ModuleName") {
            self.declared.push(name.collect_text().trim().to_owned());
        }
    }

    fn walk(&mut self, node: &CstNode) {
        let before = self.declared.len();
        let is_scope = match node.kind.as_str() {
            "Structure" | "Signature" | "ModuleBindingBody" | "ModuleExpr" | "ModuleType"
            | "OpenExpr" | "MatchCase" => true,
            // The modules of `let (module M) = e` stay in scope after the binding.
            "LetBindingBody" => node.child_rule("ValIdent").is_some(),
            "ModLongident" | "ModExtLongident" => {
                self.path(&node.collect_text());
                false
            }
            "MtyLongident" if node.child_rule("ModExtComponent").is_some() => {
                self.path(&node.collect_text());
                false
            }
            // `B` is a constructor, and `B.C` is a constructor of the module `B`.
            "ConstrLongident" if node.child_rule("Dot").is_none() => {
                let text = node.collect_text();
                if text.contains('.') {
                    self.path(&text);
                }
                return;
            }
            "IncludeStmt" => {
                if let Some(Some(body)) = struct_of(node) {
                    body.children.iter().for_each(|c| self.walk(c));
                    return;
                }
                false
            }
            "RecModuleBindings" => {
                self.declare(node);
                for other in node.child_rules("AndModuleBinding") {
                    self.declare(other);
                }
                false
            }
            _ => false,
        };
        node.children.iter().for_each(|c| self.walk(c));
        if is_scope {
            self.declared.truncate(before);
        }
        self.declare(node);
    }
}

/// The inputs in the order they run: the files that a file uses run before it, the others in the
/// order of the command, and the entry, the first input, last.
fn init_order(files: &[String], uses: &[Vec<usize>]) -> Result<Vec<usize>, String> {
    fn visit(
        file: usize,
        files: &[String],
        uses: &[Vec<usize>],
        path: &mut Vec<usize>,
        order: &mut Vec<usize>,
    ) -> Result<(), String> {
        if order.contains(&file) {
            return Ok(());
        }
        if let Some(start) = path.iter().position(|f| *f == file) {
            let cycle = &path[start..];
            let first = (0..cycle.len()).min_by_key(|k| cycle[*k]).unwrap_or(0);
            let names: Vec<&str> = (0..=cycle.len())
                .map(|k| files[cycle[(first + k) % cycle.len()]].as_str())
                .collect();
            return Err(format!(
                "cyclic dependency between files: {}",
                names.join(" -> ")
            ));
        }
        path.push(file);
        for used in in_command_order(uses[file].iter().copied()) {
            visit(used, files, uses, path, order)?;
        }
        path.pop();
        order.push(file);
        Ok(())
    }
    let mut order = Vec::new();
    for file in in_command_order(0..files.len()) {
        visit(file, files, uses, &mut Vec::new(), &mut order)?;
    }
    Ok(order)
}

/// The entry is the first input of the command, and runs last.
fn in_command_order(files: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut files: Vec<usize> = files.collect();
    files.sort_by_key(|f| (*f == 0, *f));
    files
}

/// A function `name` that makes `calls` in order.
fn call_all(name: String, mut calls: Vec<FrontendExpr>, funcs: &mut Vec<FrontendFunc>) {
    let mut parts = 0;
    while calls.len() > CALLS_MAX {
        let mut outer = Vec::new();
        while !calls.is_empty() {
            let rest = calls.split_off(calls.len().min(CALLS_MAX));
            let part = format!("{name}_{parts}");
            parts += 1;
            funcs.push(simple_fn(&part, false, Vec::new(), sequence(calls)));
            outer.push(app(part, Vec::new()));
            calls = rest;
        }
        calls = outer;
    }
    funcs.push(simple_fn(name, false, Vec::new(), sequence(calls)));
}

fn sequence(calls: Vec<FrontendExpr>) -> FrontendExpr {
    calls
        .into_iter()
        .enumerate()
        .rev()
        .fold(int(0), |rest, (k, call)| {
            let_in(format!("_i{k}"), call, rest)
        })
}

pub(crate) fn module_of(src: &SourceText) -> ModulePath {
    crate::lower::module_path_from_path(&src.path)
}

/// The function that runs the top level of the whole program, once.
fn program_init(entry: &SourceText) -> String {
    generated_symbol(&module_of(entry), 0, "program_init")
}

/// Take the function [`FILE_INIT`] out of each input, and add a module that runs them in order
/// and the entry that calls it.
pub(crate) fn add_init(
    sources: &[SourceText],
    mods: &mut Vec<FrontendCoreModule>,
) -> Result<(), String> {
    let Some(entry) = sources.first() else {
        return Ok(());
    };
    let index: BTreeMap<String, usize> = sources
        .iter()
        .enumerate()
        .filter(|(_, src)| src.path.extension().is_none_or(|ext| ext != "mli"))
        .map(|(i, src)| (module_of(src).dotted(), i))
        .collect();
    let mut uses = vec![Vec::new(); sources.len()];
    let mut steps = vec![Vec::new(); sources.len()];
    for (i, (src, m)) in sources.iter().zip(mods.iter_mut()).enumerate() {
        let name = generated_symbol(&module_of(src), i, FILE_INIT);
        let Some(at) = m.funcs.iter().position(|f| f.name == name) else {
            continue;
        };
        let init = m.funcs.remove(at);
        uses[i] = init
            .params
            .iter()
            .filter_map(|m| index.get(m).copied())
            .collect();
        let mut body = init.body;
        while let FrontendExpr::Let {
            value, body: rest, ..
        } = &mut body
        {
            steps[i].push(std::mem::replace(&mut **value, unit()));
            let rest = std::mem::replace(&mut **rest, unit());
            body = rest;
        }
    }
    let names: Vec<String> = sources
        .iter()
        .map(|src| match src.path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => src.path.display().to_string(),
        })
        .collect();
    let mut funcs = Vec::new();
    let mut files = Vec::new();
    for i in init_order(&names, &uses)? {
        if steps[i].is_empty() {
            continue;
        }
        let name = generated_symbol(&module_of(&sources[i]), i, "init");
        call_all(name.clone(), std::mem::take(&mut steps[i]), &mut funcs);
        files.push(app(name, Vec::new()));
    }
    let init = program_init(entry);
    let once = derived_symbol(&init, "once");
    call_all(once.clone(), files, &mut funcs);
    funcs.push(simple_fn(&init, false, Vec::new(), app(once, Vec::new())));
    let mut m = make_module("ocaml", builtin_ctors(), funcs);
    m.cafs.push(CafDecl {
        func: init.clone(),
        origin: None,
    });
    mods.push(m);
    if let Some(first) = mods.first_mut() {
        first.funcs.push(exit::entry(&init));
    }
    exit::add_functions(sources, mods);
    Ok(())
}

/// Make the functions `exports` the public ones of a library: nobody calls `mimoid_entry`, so
/// each of them first runs the top level, once. The program itself calls the function behind.
pub fn export_functions(
    sources: &[SourceText],
    mods: &mut Vec<FrontendCoreModule>,
    exports: &[String],
) -> Result<(), String> {
    let (Some(entry), false) = (sources.first(), exports.is_empty()) else {
        return Ok(());
    };
    let init = program_init(entry);
    let mut wrappers = Vec::new();
    let mut renamed = BTreeMap::new();
    for sym in exports.iter().collect::<BTreeSet<_>>() {
        let f = mods
            .iter()
            .flat_map(|m| &m.funcs)
            .find(|f| f.name == *sym && f.is_pub)
            .ok_or_else(|| format!("--export {sym}: the program has no such function"))?;
        if sym == "mimoid_entry" {
            continue;
        }
        let inner = derived_symbol(sym, "exported");
        let args = f.params.iter().map(mimoid_lang_common::ir::var).collect();
        wrappers.push(FrontendFunc {
            body: let_in(
                "_init",
                app(init.clone(), Vec::new()),
                app(inner.clone(), args),
            ),
            ..f.clone()
        });
        renamed.insert(sym.clone(), inner);
    }
    let rename = |name: &mut String| {
        if let Some(inner) = renamed.get(name) {
            name.clone_from(inner);
        }
    };
    for m in mods.iter_mut() {
        for f in &mut m.funcs {
            rename(&mut f.name);
            f.is_pub &= f.name == "mimoid_entry";
            for_each_ref_mut(&mut f.body, &mut |name| rename(name));
        }
        for caf in &mut m.cafs {
            rename(&mut caf.func);
        }
    }
    if !exports.iter().any(|sym| sym == "mimoid_entry") {
        exit::remove_entry(mods);
    }
    if let Some(last) = mods.last_mut() {
        last.funcs.extend(wrappers);
    }
    Ok(())
}
