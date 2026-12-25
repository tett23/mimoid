//! The functions of the library that add or compare the items of a collection, like `List.sum` and
//! `List.sort`. The embedded library adds and compares integers of the machine, so the operation
//! for another type is chosen here, by the type that the inference found for the function.

use super::integer::{OVERFLOW, exception, is_exact};
use super::operators::{undetermined, unsupported};
use super::{
    Binding, LowerCtx, TypedExpr, atomic_base_ident, dot_target_name, error_at, fsharp_core_chunk,
};
use crate::typeck::{ARRAY, BIGINT, FLOAT, FLOAT32, LIST, SEQ, argument_of, is_integer};
use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::exact;
use mimoid_lang_common::infer::{is_determined, place_of};
use mimoid_lang_common::ir::{app, bool_lit, call_closure, if_else, int, let_in, prim, var};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

const MODULES: [&str; 8] = [
    "List",
    "Array",
    "Seq",
    "Option",
    "ValueOption",
    "Result",
    "Map",
    "Set",
];

/// The functions of `Map` and `Set` that compare keys. Their first parameter in the embedded
/// library is the function that compares the keys.
const KEYED: [&str; 22] = [
    "Map.add",
    "Map.change",
    "Map.containsKey",
    "Map.find",
    "Map.ofArray",
    "Map.ofList",
    "Map.ofSeq",
    "Map.remove",
    "Map.tryFind",
    "Set.add",
    "Set.contains",
    "Set.difference",
    "Set.intersect",
    "Set.isSubset",
    "Set.isSuperset",
    "Set.map",
    "Set.ofArray",
    "Set.ofList",
    "Set.ofSeq",
    "Set.remove",
    "Set.union",
    "Set.unionMany",
];

/// A function of the module that lists, sequences and arrays share.
pub(super) fn shared(name: &str) -> String {
    qualified_symbol(&ModulePath::from_dotted("__CoreList"), name)
}

/// The types of the parameters and of the result of a function.
fn signature(ty: &Ty) -> (Vec<&Ty>, &Ty) {
    let mut params = Vec::new();
    let mut result = ty;
    while let Ty::Pi { dom, cod, .. } = result {
        params.push(&**dom);
        result = cod;
    }
    (params, result)
}

impl LowerCtx {
    /// The module and the name of the function of the embedded library that `path` names. A module
    /// `List` of the inputs takes the place of that of the library.
    pub(crate) fn library_name(&self, path: &[String]) -> Option<(&'static str, String)> {
        if self.is_stdlib_unit {
            return None;
        }
        let resolved = self.resolve_name(path)?;
        let (module, name) = resolved.symbol().split_once("__")?;
        let module = *MODULES.iter().find(|m| **m == module)?;
        let entry = self.env.modules.get(&ModulePath::from_dotted(module))?;
        let (_, library) = fsharp_core_chunk(module).ok()??;
        let is_library = library.modules.iter().any(|m| {
            let symbols = m.names.iter().map(|n| &n.symbol);
            m.path == entry.path && symbols.eq(entry.names.iter().map(|n| &n.symbol))
        });
        is_library.then(|| (module, name.to_owned()))
    }

    /// The function at the start of `atomic` for the types of its arguments, and the number of
    /// postfixes that its name takes. `None` when the function of the library works for them, or
    /// when the name is not that of a function of the library.
    pub(super) fn library_function(
        &mut self,
        atomic: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Option<(TypedExpr, usize)>, String> {
        let Some(core) = atomic.child_rule("AtomCore") else {
            return Ok(None);
        };
        let Some(base) = atomic_base_ident(core).filter(|b| !env.contains_key(b)) else {
            return Ok(None);
        };
        let postfixes = atomic.child_rules("PostFix");
        let member = postfixes
            .first()
            .and_then(|p| p.child_rule("DotTarget"))
            .map(dot_target_name);
        let taken = usize::from(member.is_some());
        let path: Vec<String> = std::iter::once(base).chain(member).collect();
        let Some((module, name)) = self.library_name(&path) else {
            return Ok(None);
        };
        let place = match postfixes.first().filter(|_| taken == 1) {
            Some(last) => (place_of(atomic).0, place_of(last).1),
            None => place_of(core),
        };
        let tables = &self.env.inference.tables;
        let ty = tables.get(self.input_index).and_then(|t| t.get(place));
        let ty = ty.cloned().unwrap_or(Ty::Undetermined);
        let f = self
            .choose_function(module, &name, &ty)
            .map_err(|why| error_at(core, &why))?;
        Ok(f.map(|f| (self.typed(place, f), taken)))
    }

    fn choose_function(
        &mut self,
        module: &'static str,
        name: &str,
        ty: &Ty,
    ) -> Result<Option<TypedExpr>, String> {
        let called = format!("{module}.{name}");
        let (params, result) = signature(ty);
        if name == "sum" || name == "sumBy" {
            if !is_determined(result) {
                return Err(undetermined(&called));
            }
            return self.sum(module, &called, name == "sumBy", result).map(Some);
        }
        if KEYED.contains(&called.as_str()) {
            return self.keyed(module, name, &params, result).map(Some);
        }
        let item = |t: &&Ty| {
            [LIST, ARRAY, SEQ]
                .iter()
                .find_map(|c| argument_of(t, c).cloned())
        };
        let key = match (module, name) {
            ("Map" | "Set", _) => None,
            (_, "contains") => params.first().map(|&t| t.clone()),
            (_, "sort" | "sortDescending" | "sortInPlace" | "min" | "max" | "distinct") => {
                params.first().and_then(item)
            }
            (
                _,
                "sortBy" | "sortByDescending" | "sortInPlaceBy" | "minBy" | "maxBy" | "distinctBy"
                | "groupBy",
            ) => params
                .first()
                .map(|projection| signature(projection).1.clone()),
            _ => None,
        };
        let is_equality = ["contains", "distinct", "distinctBy", "groupBy"].contains(&name);
        let is_undecided = |key: &&Ty| {
            if is_equality {
                self.has_two_equalities(key)
            } else {
                self.has_no_order(key)
            }
        };
        if let Some(key) = key.as_ref().filter(is_undecided) {
            return Err(unsupported(&called, key));
        }
        if name == "groupBy" && !key.as_ref().is_some_and(is_determined) {
            return Err(undetermined(&called));
        }
        // The library compares the values of a type variable as integers.
        let Some(key) = key.filter(|key| is_determined(key) && self.needs_comparison(key)) else {
            return Ok(None);
        };
        self.compare_items(module, name, &key)
            .ok_or_else(|| unsupported(&called, &key))
            .map(Some)
    }

    /// The function `name` of `Map` or `Set` that compares keys, with the function that compares
    /// those of its type.
    fn keyed(
        &mut self,
        module: &str,
        name: &str,
        params: &[&Ty],
        result: &Ty,
    ) -> Result<TypedExpr, String> {
        let called = format!("{module}.{name}");
        let is_collection = |t: &&Ty| t.head_con() == Some(module);
        // The result of `Map.find` may be another map, and that of `Set.map` has other items.
        let collection = params
            .last()
            .copied()
            .filter(|_| called != "Set.map")
            .filter(is_collection)
            .or_else(|| Some(result).filter(is_collection));
        let key = collection
            .and_then(|t| t.spine().1.first().map(|&key| key.clone()))
            .filter(is_determined)
            .ok_or_else(|| undetermined(&called))?;
        let [x, y] = ["_x", "_y"].map(|n| self.fresh.fresh(n));
        let value = |v: &String| TypedExpr::scalar(var(v)).of_type(&key);
        let order = self
            .choose_order("compare", &value(&x), &value(&y))
            .ok_or_else(|| unsupported(&called, &key))?;
        let order = self.lift_closure(vec![x, y], order.expr, &BTreeSet::new());
        let path = [module.to_owned(), name.to_owned()];
        let function = self
            .resolve_name(&path)
            .ok_or_else(|| format!("unresolved name `{called}`"))?;
        Ok(self.apply_resolved(function, vec![TypedExpr::scalar(order)]))
    }

    /// `sum`, or `sumBy` when `is_projected` is set, for items of the type `ty`.
    fn sum(
        &mut self,
        module: &str,
        called: &str,
        is_projected: bool,
        ty: &Ty,
    ) -> Result<TypedExpr, String> {
        let [f, items, total, item] =
            ["_f", "_items", "_total", "_item"].map(|n| self.fresh.fresh(n));
        let value = if is_projected {
            call_closure(var(&f), vec![var(&item)])
        } else {
            var(&item)
        };
        let next = self.checked_add(called, ty, var(&total), value)?;
        let is_float = [Ty::con(FLOAT), Ty::con(FLOAT32)].contains(ty);
        let zero = if is_float {
            FrontendExpr::FloatLit(0.0)
        } else if is_exact(ty) {
            exact::lit(0)
        } else {
            int(0)
        };
        let step = self.lift_closure(vec![total, item], next, &BTreeSet::from([f.clone()]));
        let fold = match module {
            "Array" | "Seq" => qualified_symbol(&ModulePath::from_dotted(module), "fold"),
            _ => shared("fold"),
        };
        let body = app(fold, vec![step, zero, var(&items)]);
        let params = if is_projected {
            vec![f, items]
        } else {
            vec![items]
        };
        Ok(TypedExpr::scalar(self.lift_closure(
            params,
            body,
            &BTreeSet::new(),
        )))
    }

    /// `total + value`, which is an exception when the result is not in the range of an integer
    /// type `ty`. `total` is a variable.
    fn checked_add(
        &mut self,
        called: &str,
        ty: &Ty,
        total: FrontendExpr,
        value: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        if [Ty::con(FLOAT), Ty::con(FLOAT32), Ty::con(BIGINT)].contains(ty) {
            let [l, r] = [total, value].map(|e| TypedExpr::scalar(e).of_type(ty));
            return Ok(self.operate("+", l, r)?.expr);
        }
        let size = self.integer_size(ty).filter(|_| is_integer(ty));
        let (low, high) = match size {
            Some((bits, true)) if bits < 64 => (-(1 << (bits - 1)), (1 << (bits - 1)) - 1),
            Some((bits, false)) if bits < 64 => (0, (1 << bits) - 1),
            Some((_, true)) => (i64::MIN, i64::MAX),
            _ => return Err(unsupported(called, ty)),
        };
        let [x, sum] = ["_value", "_sum"].map(|n| self.fresh.fresh(n));
        let is_outside = if low == i64::MIN {
            // The sum of two numbers with one sign has the other sign.
            let changed = |e| prim(PrimOp::BitXor, vec![e, var(&sum)]);
            let both = prim(
                PrimOp::BitAnd,
                vec![changed(total.clone()), changed(var(&x))],
            );
            prim(PrimOp::Lt, vec![both, int(0)])
        } else {
            let is_low = prim(PrimOp::Lt, vec![var(&sum), int(low)]);
            let is_high = prim(PrimOp::Gt, vec![var(&sum), int(high)]);
            if_else(is_low, bool_lit(true), is_high)
        };
        let overflow = exception(OVERFLOW);
        let checked = if_else(is_outside, overflow, var(&sum));
        let added = prim(PrimOp::Add, vec![total, var(&x)]);
        Ok(let_in(&x, value, let_in(&sum, added, checked)))
    }

    /// The function `name` that compares the items of a collection, or their keys, of the type
    /// `key`.
    fn compare_items(&mut self, module: &str, name: &str, key: &Ty) -> Option<TypedExpr> {
        let own = |f: &str| qualified_symbol(&ModulePath::from_dotted(module), f);
        let is_array = module == "Array";
        let [f, items, x, y] = ["_f", "_items", "_x", "_y"].map(|n| self.fresh.fresh(n));
        let is_projected = name.contains("By");
        let captured = BTreeSet::from([f.clone()]);
        let projected = |v: &String| {
            let e = if is_projected {
                call_closure(var(&f), vec![var(v)])
            } else {
                var(v)
            };
            TypedExpr::scalar(e).of_type(key)
        };
        let value = |v: &String| TypedExpr::scalar(var(v)).of_type(key);
        let of_list = |list: FrontendExpr| {
            if is_array {
                app(shared("ofArray"), vec![list])
            } else {
                list
            }
        };
        // The message for a collection without items names the kind of the collection.
        let filled = || app(own("__filled"), vec![var(&items)]);
        let body = match name {
            "contains" => {
                let is_equal = self.operate("=", value(&x), value(&f)).ok()?.expr;
                let test = self.lift_closure(vec![x], is_equal, &captured);
                let exists = match module {
                    "List" => shared("exists"),
                    _ => own("exists"),
                };
                app(exists, vec![test, var(&items)])
            }
            "sort" | "sortBy" | "sortDescending" | "sortByDescending" | "sortInPlace"
            | "sortInPlaceBy" => {
                let (first, second) = if name.contains("Descending") {
                    (&y, &x)
                } else {
                    (&x, &y)
                };
                let order = self
                    .choose_order("compare", &projected(first), &projected(second))?
                    .expr;
                let order = self.lift_closure(vec![x, y], order, &captured);
                let sort = match (module, name.contains("InPlace")) {
                    ("Array", true) => own("sortInPlaceWith"),
                    ("Array" | "Seq", false) => own("sortWith"),
                    _ => shared("sortWith"),
                };
                app(sort, vec![order, var(&items)])
            }
            "min" | "max" => {
                let op = if name == "min" { "<" } else { ">" };
                let is_better = self.operate(op, value(&y), value(&x)).ok()?.expr;
                let better = if_else(is_better, var(&y), var(&x));
                let better = self.lift_closure(vec![x, y], better, &captured);
                let (reduce, items) = match module {
                    "Array" => (own("reduce"), filled()),
                    "Seq" => (own("reduce"), var(&items)),
                    _ => (shared("reduce"), filled()),
                };
                app(reduce, vec![better, items])
            }
            "minBy" | "maxBy" => {
                let op = if name == "minBy" { "<" } else { ">" };
                let is_better = self.operate(op, value(&x), value(&y)).ok()?.expr;
                let is_better = self.lift_closure(vec![x, y], is_better, &captured);
                let args = vec![is_better, var(&f), of_list(filled())];
                app(shared("__bestWith"), args)
            }
            "distinct" | "distinctBy" | "groupBy" => {
                let is_equal = self.operate("=", value(&x), value(&y)).ok()?.expr;
                // A `nan` is one item, although it is not equal to itself.
                let is_equal = if [Ty::con(FLOAT), Ty::con(FLOAT32)].contains(key) {
                    let is_nan = |v: &String| prim(PrimOp::FNe, vec![var(v), var(v)]);
                    let both = if_else(is_nan(&x), is_nan(&y), bool_lit(false));
                    if_else(is_equal, bool_lit(true), both)
                } else {
                    is_equal
                };
                let is_equal = self.lift_closure(vec![x, y], is_equal, &captured);
                let projection = if is_projected {
                    var(&f)
                } else {
                    let same = self.fresh.fresh("_same");
                    self.lift_closure(vec![same.clone()], var(same), &captured)
                };
                match module {
                    "Seq" if name == "groupBy" => {
                        app(own("__groupWith"), vec![is_equal, projection, var(&items)])
                    }
                    "Seq" => app(
                        own("__distinctWith"),
                        vec![is_equal, projection, var(&items)],
                    ),
                    _ => {
                        let args = vec![is_equal, projection, of_list(var(&items))];
                        let list = app(shared("__distinctWith"), args);
                        if is_array {
                            app(shared("toArray"), vec![list])
                        } else {
                            list
                        }
                    }
                }
            }
            _ => return None,
        };
        let params = if is_projected || name == "contains" {
            vec![f, items]
        } else {
            vec![items]
        };
        let closure = self.lift_closure(params, body, &BTreeSet::new());
        Some(TypedExpr::scalar(closure))
    }
}
