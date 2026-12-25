//! The values of the modules, which are computed at most once for each file (ADR 0316).
//!
//! A file has one function that computes its values and runs its `do` in the order of the source.
//! The entry point calls that of its own file. Every read and write of a value calls that of the
//! file with the value first, and the second call does nothing.

use super::{LowerCtx, TAG_NONE, TAG_SOME};
use crate::typeck::{core_of, is_lambda, is_value};
use mimoid::frontend_ir::{CafDecl, FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, if_else, let_in, make_con, prim, simple_fn, unit,
    unsupported as stop, var,
};
use mimoid_lang_common::names::derived_symbol;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

/// The end of the name that stands for the setter of a `mutable` value in the table of names. No
/// source can have it.
pub(super) const SETTER: &str = "@set";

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
        let cell = derived_symbol(sym, "cell");
        self.define_cell(&cell, make_con(TAG_NONE, "None", Vec::new()));
        let write = |value| prim(PrimOp::RefSet, vec![app(&cell, Vec::new()), some(value)]);
        self.run_once(write(value));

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
            let body = let_in(done, init, write(var(&new)));
            self.define_function(&setter, true, vec![new], body);
        }
    }

    /// The function that computes the values of this file, when it has any.
    pub(super) fn define_init(&mut self) -> Option<String> {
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
        let started = format!("{init}_started");
        self.define_cell(&started, bool_lit(false));
        let started = || app(&started, Vec::new());
        let mark = prim(PrimOp::RefSet, vec![started(), bool_lit(true)]);
        let steps = self.call_all(&steps, unit());
        let compute = let_in(self.fresh.fresh("_started"), mark, steps);
        let is_started = prim(PrimOp::RefGet, vec![started()]);
        let body = if_else(is_started, unit(), compute);
        self.define_function(&init, true, Vec::new(), body);
        Some(init)
    }

    /// A function that calls `init` and then `target`.
    pub(super) fn after_init(&mut self, init: &str, target: &str) -> String {
        let name = format!("{init}_entry");
        let body = self.call_all(&[init.to_owned()], app(target, Vec::new()));
        self.define_function(&name, true, Vec::new(), body);
        name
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
