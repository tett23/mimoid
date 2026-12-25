//! The values of the modules, which are computed at most once for each file (ADR 0316).
//!
//! A file has one function that computes its values and runs its `do` in the order of the source.
//! The entry point calls that of its own file. Every read and write of a value calls that of the
//! file with the value first, and the second call does nothing. When an exception ends the first
//! call, each later one throws an exception too (ADR 0325).

use super::exceptions::{TYPE_INITIALIZATION, exception};
use super::scopes::Meaning;
use super::{
    LowerCtx, PatArm, TAG_NONE, TAG_SOME, builtin_ctor, incomplete_match, is_private,
    module_path_from_path, pattern_names, unsupported_declaration,
};
use crate::typeck::{core_of, is_lambda, is_value};
use mimoid::frontend_ir::{CafDecl, FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::ir::{
    app, case_expr, if_else, int, let_in, make_con, p2, prim, simple_fn, str_lit, throw_expr,
    try_catch, unit, unsupported as stop, var,
};
use mimoid_lang_common::names::derived_symbol;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The end of the name that stands for the setter of a `mutable` value in the table of names. No
/// source can have it.
pub(super) const SETTER: &str = "@set";

/// The marks of the function that computes the values of a file: it did not start, it started or
/// ended, and an exception ended it.
const NEW: i64 = 0;
const STARTED: i64 = 1;
const FAILED: i64 = 2;

/// The number of steps that one function runs, which keeps the nesting of expressions small.
const STEPS: usize = 256;

/// The values of a file so far.
#[derive(Debug, Clone, Default)]
pub(super) struct TopValues {
    /// The functions to call, in order.
    steps: Vec<String>,
    /// The functions that make a cell, once.
    cells: Vec<String>,
}

impl TopValues {
    pub(super) fn into_cafs(self) -> Vec<CafDecl> {
        let caf = |func| CafDecl { func, origin: None };
        self.cells.into_iter().map(caf).collect()
    }
}

/// The function that sets the `mutable` value `sym`.
pub(super) fn setter_symbol(sym: &str) -> String {
    derived_symbol(sym, "set")
}

fn cell_symbol(sym: &str) -> String {
    derived_symbol(sym, "cell")
}

/// Set the variable `sym`.
fn write(sym: &str, value: FrontendExpr) -> FrontendExpr {
    let cell = app(cell_symbol(sym), Vec::new());
    prim(PrimOp::RefSet, vec![cell, some(value)])
}

fn some(value: FrontendExpr) -> FrontendExpr {
    make_con(TAG_SOME, "Some", vec![value])
}

/// Whether the inference found a type for which a value can be used at several types.
fn is_polymorphic(ty: &Ty) -> bool {
    fn has_variable(ty: &Ty) -> bool {
        match ty {
            Ty::Var(_) | Ty::Meta(_) => true,
            Ty::App(f, a) => has_variable(f) || has_variable(a),
            Ty::Pi { dom, cod, .. } => has_variable(dom) || has_variable(cod),
            _ => false,
        }
    }
    has_variable(ty) && !ty.has_undetermined()
}

impl LowerCtx {
    fn define_function(&self, name: &str, is_pub: bool, params: Vec<String>, body: FrontendExpr) {
        self.funcs
            .borrow_mut()
            .push(simple_fn(name, is_pub, params, body));
    }

    fn init_symbol(&self) -> String {
        format!("__mimoid_init_{}", self.input_index)
    }

    /// Whether the value that `block` gives is computed once. A constant, a function and a value
    /// with a type variable are the same each time.
    pub(super) fn is_computed_once(&self, block: &CstNode, is_mutable: bool) -> bool {
        if self.is_stdlib_unit {
            return false;
        }
        if is_mutable {
            return true;
        }
        if super::eval_literal_block(block).is_some() || is_lambda(core_of(block)) {
            return false;
        }
        let table = self.env.inference.tables.get(self.input_index);
        let ty = block
            .child_rule("BlockAt")
            .and_then(|at| table?.get(place_of(at)));
        !(is_value(block) && ty.is_some_and(is_polymorphic))
    }

    /// Give other modules and this one the name of the setter of the `mutable` value `name`.
    pub(super) fn register_value_setter(&mut self, name: &str) {
        let setter = format!("{name}{SETTER}");
        self.fn_arities.insert(self.top_sym(&setter), 1);
        if self.private_names.contains(name) {
            self.private_names.insert(setter.clone());
        }
        self.module_fns.insert(setter);
    }

    /// The setter of the value `get`, which `path` names.
    pub(super) fn value_setter(&self, path: &[String], get: &str) -> Option<String> {
        let (name, module) = path.split_last()?;
        let mut path = module.to_vec();
        path.push(format!("{name}{SETTER}"));
        let set = self.resolve_name(&path)?.symbol().to_owned();
        // The two names may come from two modules.
        (set == setter_symbol(get)).then_some(set)
    }

    /// A function whose result is one cell with `content`.
    fn define_cell(&mut self, name: &str, content: FrontendExpr) {
        // The body of a function that is computed once cannot make a cell itself (ADR 0162).
        let new = format!("{name}_new");
        self.define_function(&new, false, Vec::new(), prim(PrimOp::RefNew, vec![content]));
        self.define_function(name, false, Vec::new(), app(new, Vec::new()));
        self.values.cells.push(name.to_owned());
    }

    /// Run `e` when the values of this file are computed.
    pub(super) fn run_once(&mut self, e: FrontendExpr) {
        let index = self.values.steps.len();
        let step = format!("{}_step_{index}", self.init_symbol());
        self.define_function(&step, false, Vec::new(), e);
        self.values.steps.push(step);
    }

    /// The value `sym`, which is `value` until `setter` changes it.
    pub(super) fn define_value(&mut self, sym: &str, setter: Option<String>, value: FrontendExpr) {
        self.define_variable(sym, setter);
        self.run_once(write(sym, value));
    }

    /// Give the variables of the pattern at the head of `b` names. A name with a capital is
    /// that of a case when some input has such a case.
    pub(super) fn register_pattern(&mut self, b: &CstNode, from: usize) {
        for name in self.pattern_variables(b) {
            if is_private(b) {
                self.private_names.insert(name.clone());
            }
            self.module_fns.insert(name.clone());
            if b.has_token("mutable") {
                self.register_value_setter(&name);
            }
            let symbol = self.top_sym(&name);
            self.fn_ret_float.insert(symbol.clone(), false);
            self.fn_arities.insert(symbol, 0);
            self.declare(&name, from, place_of(b).0, Meaning::Value(None));
        }
    }

    fn pattern_variables(&self, b: &CstNode) -> BTreeSet<String> {
        let is_case = |name: &String| {
            name.starts_with(char::is_uppercase)
                && (builtin_ctor(std::slice::from_ref(name)).is_some()
                    || self.known_ctors.contains_key(name)
                    || self.env.modules.is_empty()
                    || !self.env.constructors_named(name).is_empty())
        };
        let names = b.child_rule("HeadPattern").map(pattern_names);
        let mut names = names.unwrap_or_default();
        names.retain(|name| !is_case(name));
        names.into_iter().collect()
    }

    /// `let (a, b) = e`: compute `e` once, and keep the variables like values.
    pub(super) fn define_pattern(&mut self, b: &CstNode) -> Result<(), String> {
        let unsupported = || unsupported_declaration(b);
        let block = b.child_rule("Block").ok_or_else(unsupported)?;
        let value = self.lower_block(block, &BTreeMap::new(), &BTreeSet::new())?;
        let head = b.child_rule("HeadPattern").ok_or_else(unsupported)?;
        let pattern = self.lower_pattern(head.child_rule("Pattern").ok_or_else(unsupported)?)?;
        let names = self.pattern_variables(b);
        let symbols: BTreeMap<String, String> = names
            .iter()
            .map(|name| (name.clone(), self.top_sym(name)))
            .collect();
        for symbol in symbols.values() {
            let setter = b.has_token("mutable").then(|| setter_symbol(symbol));
            self.define_variable(symbol, setter);
        }
        let bound = RefCell::new(BTreeSet::new());
        let arm: PatArm<'_> = (
            pattern,
            None,
            Box::new(|variables, _, _| {
                bound.borrow_mut().extend(variables.keys().cloned());
                variables.iter().fold(unit(), |rest, (name, value)| {
                    let symbol = symbols.get(name).map_or("", String::as_str);
                    let_in(format!("_set_{value}"), write(symbol, var(value)), rest)
                })
            }),
        );
        let matched = self.fresh.fresh("_let");
        let scope = BTreeSet::from([matched.clone()]);
        let body = self.match_value(&matched, vec![arm], incomplete_match(), &scope)?;
        // The names are read before the `open`s of the file, so a name with a capital can turn
        // out to be another kind of name.
        if *bound.borrow() != names {
            return Err(unsupported());
        }
        self.run_once(let_in(matched, value.expr, body));
        Ok(())
    }

    /// The functions that read and set the variable `sym`, which has no value yet.
    fn define_variable(&mut self, sym: &str, setter: Option<String>) {
        let cell = cell_symbol(sym);
        self.define_cell(&cell, make_con(TAG_NONE, "None", Vec::new()));

        let init = app(self.init_symbol(), Vec::new());
        let [done, value] = ["_init", "_value"].map(|n| self.fresh.fresh(n));
        let why = format!("the value `{sym}` is used before it is computed");
        let early = stop(&mut self.fresh, &why);
        let found = FrontendAlt {
            tag: TAG_SOME,
            ctor_name: "Some".to_owned(),
            bindings: vec![value.clone()],
            body: var(&value),
        };
        let stored = prim(PrimOp::RefGet, vec![app(&cell, Vec::new())]);
        let read = case_expr(stored, vec![found], Some(early));
        self.define_function(sym, true, Vec::new(), let_in(done, init.clone(), read));
        if let Some(setter) = setter {
            let [done, new] = ["_init", "_new"].map(|n| self.fresh.fresh(n));
            let body = let_in(done, init, write(sym, var(&new)));
            self.define_function(&setter, true, vec![new], body);
        }
    }

    /// The function that computes the values of this file, when it has any. It throws the
    /// exception that ends it as it is when `is_program` is set, and otherwise one that says that
    /// the file has no values.
    pub(super) fn define_init(&mut self, is_program: bool) -> Option<String> {
        if self.values.steps.is_empty() {
            return None;
        }
        let init = self.init_symbol();
        let mut steps = std::mem::take(&mut self.values.steps);
        while steps.len() > STEPS {
            steps = steps
                .chunks(STEPS)
                .enumerate()
                .map(|(i, part)| {
                    let name = format!("{init}_part_{}_{i}", steps.len());
                    let body = self.call_all(part, unit());
                    self.define_function(&name, false, Vec::new(), body);
                    name
                })
                .collect();
        }
        let state = format!("{init}_state");
        self.define_cell(&state, int(NEW));
        let failure = format!("{init}_failure");
        self.define_cell(&failure, unit());
        let set = |cell: &str, value| prim(PrimOp::RefSet, vec![app(cell, Vec::new()), value]);
        let get = |cell: &str| prim(PrimOp::RefGet, vec![app(cell, Vec::new())]);
        let thrown = if is_program {
            var("_thrown")
        } else {
            let file = module_path_from_path(Path::new(&self.file)).dotted();
            let why = format!("The type initializer for '{file}' threw an exception.");
            exception(str_lit(TYPE_INITIALIZATION), str_lit(&why))
        };
        let fail = let_in(
            "_failure",
            thrown,
            let_in(
                "_kept",
                set(&failure, var("_failure")),
                let_in(
                    "_failed",
                    set(&state, int(FAILED)),
                    throw_expr(var("_failure")),
                ),
            ),
        );
        let steps = try_catch(self.call_all(&steps, unit()), "_thrown", fail);
        let compute = let_in("_started", set(&state, int(STARTED)), steps);
        let is_in = |mark| p2(PrimOp::Eq, get(&state), int(mark));
        let again = if_else(is_in(FAILED), throw_expr(get(&failure)), unit());
        let body = if_else(is_in(NEW), compute, again);
        self.define_function(&init, true, Vec::new(), body);
        Some(init)
    }

    fn call_all(&self, functions: &[String], last: FrontendExpr) -> FrontendExpr {
        functions
            .iter()
            .enumerate()
            .rev()
            .fold(last, |rest, (i, f)| {
                let_in(format!("_step_{i}"), app(f, Vec::new()), rest)
            })
    }
}
