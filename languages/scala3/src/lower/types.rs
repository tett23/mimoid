//! The types that a program needs when it runs (ADR 0305, 4). A function that uses the type of one
//! of its type parameters gets the type as an argument; an instance keeps those of its class.

use super::{Binding, LowerCtx};
use crate::classes::{ClassMethodMeta, linearized_ancestors, vt_key_field_get, vt_key_method};
use crate::typeck::infer::maker_of;
use mimoid::frontend_ir::{FrontendExpr, FrontendFunc};
use mimoid_lang_common::infer::{Overload, is_determined};
use mimoid_lang_common::ir::{app, closure, let_in, simple_fn, var};
use mimoid_lang_common::names::derived_symbol;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The start of the name of a type in the variables and in the fields. No name of a program starts
/// with it.
const PREFIX: &str = "%type:";

/// The variant of the function `symbol` that gets the types.
fn typed(symbol: &str) -> String {
    derived_symbol(symbol, "types")
}

/// The types that a function gets, by the names of the type parameters.
#[derive(Clone, Default)]
pub(super) struct TypeParams(Vec<String>);

impl TypeParams {
    pub(super) fn count(&self) -> usize {
        self.0.len()
    }

    /// Put the types before the other parameters.
    pub(super) fn before(&self, params: &mut Vec<String>) {
        params.splice(0..0, self.0.iter().cloned());
    }
}

impl LowerCtx {
    /// The type parameters whose types the function `symbol` needs.
    pub(super) fn needed_types(&self, symbol: &str) -> &[String] {
        let key = self.type_keys.get(symbol).map_or(symbol, String::as_str);
        let needs = self.env.inference.needs.get(key);
        needs.map_or(&[], Vec::as_slice)
    }

    // ---- Definitions ---------------------------------------------------------------

    /// Add the types that the definition `key` needs to the variables. `own` are its type
    /// parameters, which hide those around it.
    pub(super) fn bind_types(
        &mut self,
        key: &str,
        own: &[String],
        env: &mut BTreeMap<String, Binding>,
        scope: &mut BTreeSet<String>,
    ) -> TypeParams {
        for name in own {
            env.remove(&format!("{PREFIX}{name}"));
        }
        let mut params = Vec::new();
        for name in self.needed_types(key).to_vec() {
            let v = self.fresh.fresh("_type");
            env.insert(
                format!("{PREFIX}{name}"),
                Binding::Val {
                    var: v.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            scope.insert(v.clone());
            params.push(v);
        }
        TypeParams(params)
    }

    /// Add the types that an instance of `class` keeps to the variables of its methods.
    pub(super) fn bind_instance_types(&self, class: &str, env: &mut BTreeMap<String, Binding>) {
        for name in self.needed_types(&maker_of(class)) {
            let name = format!("{PREFIX}{name}");
            let field = Binding::InstanceField {
                owner_sym: class.to_owned(),
                name: name.clone(),
                is_var: false,
                is_float: false,
                is_array: false,
                is_str: false,
                outer_depth: 0,
            };
            env.insert(name, field);
        }
    }

    /// Use the types in `env`. The result are the types that were used before.
    pub(super) fn use_types(
        &mut self,
        env: &BTreeMap<String, Binding>,
    ) -> BTreeMap<String, FrontendExpr> {
        let mut types = BTreeMap::new();
        for (name, binding) in env.range(PREFIX.to_owned()..) {
            let Some(name) = name.strip_prefix(PREFIX) else {
                break;
            };
            types.insert(name.to_owned(), self.eval_binding(binding).expr);
        }
        std::mem::replace(&mut self.types, types)
    }

    /// [`Self::with_types`] for a method of an instance, whose first argument is the instance.
    pub(super) fn method_with_types(
        &mut self,
        symbol: String,
        types: TypeParams,
        params: Vec<String>,
        body: FrontendExpr,
    ) -> FrontendFunc {
        self.with_types_at(1, symbol, true, types, params, body)
    }

    /// The function `symbol` with `body`. One that needs types has two forms: the calls that do
    /// not know the types use the one without them.
    pub(super) fn with_types(
        &mut self,
        symbol: String,
        is_public: bool,
        types: TypeParams,
        params: Vec<String>,
        body: FrontendExpr,
    ) -> FrontendFunc {
        self.with_types_at(0, symbol, is_public, types, params, body)
    }

    /// The static entry of an object method. Its implementation takes the instance first.
    pub(super) fn forward_object_method(
        &mut self,
        symbol: String,
        implementation: &str,
        instance: FrontendExpr,
        types: TypeParams,
        params: Vec<String>,
    ) -> FrontendFunc {
        let mut args = vec![instance];
        args.extend(types.0.iter().map(var));
        args.extend(params.iter().map(var));
        let implementation = if types.count() == 0 {
            implementation.to_owned()
        } else {
            typed(implementation)
        };
        self.with_types(symbol, true, types, params, app(implementation, args))
    }

    /// The types come after the first `at` parameters.
    fn with_types_at(
        &mut self,
        at: usize,
        symbol: String,
        is_public: bool,
        types: TypeParams,
        params: Vec<String>,
        body: FrontendExpr,
    ) -> FrontendFunc {
        let TypeParams(types) = types;
        if types.is_empty() {
            return simple_fn(symbol, is_public, params, body);
        }
        let mut args: Vec<FrontendExpr> = params.iter().map(var).collect();
        for _ in &types {
            args.insert(at, self.type_value(&Ty::Undetermined));
        }
        let mut all = params.clone();
        all.splice(at..at, types);
        self.funcs
            .push(simple_fn(typed(&symbol), is_public, all, body));
        simple_fn(&symbol, is_public, params, app(typed(&symbol), args))
    }

    // ---- Calls ---------------------------------------------------------------------

    /// Lower a call of the function that the program names `name` with `run`. The name ends at
    /// `end`.
    pub(super) fn called<T>(
        &mut self,
        end: usize,
        name: &str,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let types = self.type_table().and_then(|t| t.call(end, name)).cloned();
        let overload = self.overload_at(end);
        let outer = std::mem::replace(&mut self.call_types, types.unwrap_or_default());
        let outer_overload = std::mem::replace(&mut self.call_overload, overload);
        let result = run(self);
        self.call_types = outer;
        self.call_overload = outer_overload;
        result
    }

    /// What the inference found for the overloaded function whose name ends at `end`.
    pub(super) fn overload_at(&self, end: usize) -> Option<Overload> {
        self.type_table()?.overload(end).cloned()
    }

    /// The values for the type arguments `names` of the call.
    fn type_arguments(&mut self, names: &[String]) -> Vec<FrontendExpr> {
        let types = self.call_types.clone();
        let of = |name| types.get(name).unwrap_or(&Ty::Undetermined);
        names.iter().map(|name| self.type_value(of(name))).collect()
    }

    /// The call of the function `symbol`.
    pub(super) fn call_of(&mut self, symbol: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
        let names = self.needed_types(symbol).to_vec();
        if names.is_empty() {
            return app(symbol, args);
        }
        let mut all = self.type_arguments(&names);
        all.extend(args);
        app(typed(symbol), all)
    }

    /// The function `symbol` as a value.
    pub(super) fn function_value(&mut self, symbol: &str) -> FrontendExpr {
        let names = self.needed_types(symbol).to_vec();
        if names.is_empty() {
            return closure(symbol, Vec::new());
        }
        let types = self.type_arguments(&names);
        closure(typed(symbol), types)
    }

    /// The captured variables of a local function and the types that it gets.
    pub(super) fn local_arguments(&mut self, symbol: &str, caps: &[String]) -> Vec<FrontendExpr> {
        let names = self.local_types.get(symbol).cloned().unwrap_or_default();
        let types = self.type_arguments(&names);
        caps.iter().map(var).chain(types).collect()
    }

    pub(super) fn note_local_types(&mut self, symbol: &str, key: &str) {
        let names = self.needed_types(key).to_vec();
        self.local_types.insert(symbol.to_owned(), names);
    }

    /// The call of the function `symbol` of the class `owner` for a value of the type `ty`.
    pub(super) fn own_call(
        &mut self,
        owner: &str,
        ty: &Ty,
        symbol: &str,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        let (head, types) = ty.spine();
        let class = self.env.inference.classes.get(owner);
        let mut map = BTreeMap::new();
        if head.head_con() == Some(owner)
            && let Some((params, _)) = class
        {
            map = (params.iter().cloned())
                .zip(types.into_iter().cloned())
                .collect();
        }
        self.call_with(map, symbol, args)
    }

    /// The call of the function `symbol` with the type arguments `types`.
    pub(super) fn call_with(
        &mut self,
        types: BTreeMap<String, Ty>,
        symbol: &str,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        let outer = std::mem::replace(&mut self.call_types, types);
        let call = self.call_of(symbol, args);
        self.call_types = outer;
        call
    }

    /// The key of the method `name` of the instances of `class`, and the types that it gets.
    pub(super) fn method_key(
        &mut self,
        class: Option<&str>,
        name: &str,
    ) -> (u32, Vec<FrontendExpr>) {
        let plain = (vt_key_method(name), Vec::new());
        let Some(class) = class else {
            return plain;
        };
        let ancestors = linearized_ancestors(class, &self.class_metas);
        let declares = |c: &&String| {
            (self.class_metas.get(*c)).is_some_and(|m| m.methods.iter().any(|d| d.name == name))
        };
        let Some(owner) = ancestors.iter().find(declares) else {
            return plain;
        };
        let owner_sym = self
            .class_metas
            .get(owner)
            .map_or(owner.as_str(), |m| m.symbol.as_str());
        let names = self.needed_types(&format!("{owner_sym}__{name}")).to_vec();
        if names.is_empty() {
            return plain;
        }
        (vt_key_method(&typed(name)), self.type_arguments(&names))
    }

    /// The entry for the calls with types of the method `method`, whose function is `symbol`, or
    /// `None` if no class of `ancestors` gets types for it.
    pub(super) fn typed_method(
        &mut self,
        ancestors: &[String],
        method: &ClassMethodMeta,
        symbol: &str,
    ) -> Option<(u32, FrontendExpr)> {
        let count = (ancestors.iter())
            .map(|c| {
                let sym = self
                    .class_metas
                    .get(c)
                    .map_or(c.as_str(), |m| m.symbol.as_str());
                self.needed_types(&format!("{sym}__{}", method.name)).len()
            })
            .find(|count| *count > 0)?;
        let key = vt_key_method(&typed(&method.name));
        if self.needed_types(symbol).len() == count {
            return Some((key, closure(typed(symbol), Vec::new())));
        }
        let args: Vec<String> = (0..=method.arity)
            .map(|_| self.fresh.fresh("_arg"))
            .collect();
        let mut params = args.clone();
        for _ in 0..count {
            params.insert(1, self.fresh.fresh("_type"));
        }
        let call = app(symbol, args.iter().map(var).collect());
        Some((key, self.lift_closure(params, call, &BTreeSet::new())))
    }

    // ---- Instances -----------------------------------------------------------------

    /// The call of the function that makes an instance of `class`, whose type is recorded at
    /// `new`.
    pub(super) fn make_instance(
        &mut self,
        class: &str,
        new: &CstNode,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        let ty = self.instance_type(new).unwrap_or(Ty::Undetermined);
        self.own_call(class, &ty, &maker_of(class), args)
    }

    /// The type of the instance that `new` makes.
    pub(super) fn instance_type(&self, new: &CstNode) -> Option<Ty> {
        let place = crate::typeck::infer::parameters_of(new);
        self.type_table()?.get(place).cloned()
    }

    /// The type of the instances of the class `class` in its own functions.
    pub(super) fn own_type(&self, class: &str) -> Ty {
        let params = self.env.inference.classes.get(class).map(|(p, _)| p);
        let params = params.into_iter().flatten();
        Ty::apps(Ty::con(class), params.map(|p| Ty::Var(p.clone())).collect())
    }

    /// The types that an instance of `ty` keeps for the classes `ancestors`: the key of each, its
    /// variable and its value.
    pub(super) fn kept_types(
        &mut self,
        ty: &Ty,
        ancestors: &[String],
    ) -> Vec<(u32, String, FrontendExpr)> {
        let mut found: BTreeMap<String, Vec<Ty>> = BTreeMap::new();
        let mut open = vec![ty.clone()];
        while let Some(ty) = open.pop() {
            let (head, args) = ty.spine();
            let Some(name) = head.head_con().filter(|n| !found.contains_key(*n)) else {
                continue;
            };
            let args: Vec<Ty> = args.into_iter().cloned().collect();
            if let Some((params, parents)) = self.env.inference.classes.get(name) {
                let map = params.iter().cloned().zip(args.clone()).collect();
                open.extend(parents.iter().map(|p| p.subst_vars(&map)));
            }
            found.insert(name.to_owned(), args);
        }
        let mut kept = Vec::new();
        for class in ancestors {
            let classes = &self.env.inference.classes;
            let params = classes.get(class).map_or_else(Vec::new, |(p, _)| p.clone());
            for name in self.needed_types(&maker_of(class)).to_vec() {
                let place = params.iter().position(|p| *p == name);
                let arg = place.and_then(|i| found.get(class)?.get(i)).cloned();
                let value = self.type_value(&arg.unwrap_or(Ty::Undetermined));
                let key = vt_key_field_get(class, &format!("{PREFIX}{name}"));
                kept.push((key, self.fresh.fresh("_type"), value));
            }
        }
        kept
    }

    // ---- Types ---------------------------------------------------------------------

    /// `ty` without the type parameters whose types the function does not have.
    pub(super) fn told(&self, ty: &Ty) -> Ty {
        let mut vars = Vec::new();
        ty.free_vars(&mut vars);
        vars.retain(|v| !self.types.contains_key(v));
        let unknown = vars.into_iter().map(|v| (v, Ty::Undetermined));
        ty.subst_vars(&unknown.collect())
    }

    /// Whether the type of a value of the type `ty` is known when the program runs.
    pub(super) fn is_told(&self, ty: &Ty) -> bool {
        let known = self.types.keys().map(|v| (v.clone(), Ty::con("Int")));
        is_determined(&ty.subst_vars(&known.collect()))
    }

    /// Whether `ty` is a type parameter whose type is known when the program runs.
    pub(super) fn is_told_param(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Var(v) if self.types.contains_key(v))
    }

    /// The variables of the types that the function has.
    pub(super) fn type_scope(&self) -> BTreeSet<String> {
        let vars = self.types.values().filter_map(|e| match e {
            FrontendExpr::Var(v) => Some(v.clone()),
            _ => None,
        });
        vars.collect()
    }

    /// `body` with the types that `kept` has.
    pub(super) fn with_kept(
        kept: Vec<(u32, String, FrontendExpr)>,
        body: FrontendExpr,
    ) -> FrontendExpr {
        kept.into_iter()
            .fold(body, |body, (_, v, value)| let_in(v, value, body))
    }
}
