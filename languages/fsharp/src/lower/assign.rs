//! The places that a program writes: `mutable` fields, items of arrays and properties (ADR 0316).

use super::choose::{Case, library};
use super::{
    Binding, LowerCtx, TypeMemberInfo, TypedExpr, atomic_base_ident, dot_target_name, error_at,
    setter_name, shown_text, single_index, storage_name, type_key, unsupported_expression,
};
use crate::typeck::core_of;
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ast_kit::{FieldPat, FieldRef, Pat};
use mimoid_lang_common::ir::{
    app, case_expr, let_in, make_con, prim, simple_fn, unsupported as stop, var,
};
use mimoid_lang_common::names::{ModulePath, NameEnv, NameKind, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The `mutable` fields of a record.
#[derive(Debug, Clone, Default)]
pub(super) struct RecordLayout {
    mutable: BTreeSet<usize>,
    is_struct: bool,
}

/// The records of `env` with a `mutable` field, by the symbol of the constructor.
pub(super) fn record_layouts(env: &NameEnv) -> BTreeMap<String, RecordLayout> {
    let mut layouts: BTreeMap<String, RecordLayout> = BTreeMap::new();
    for entry in env.modules.values() {
        for name in &entry.names {
            if let NameKind::Field {
                index,
                mutable: true,
                ..
            } = name.kind
            {
                let layout = layouts.entry(name.symbol.clone()).or_default();
                layout.mutable.insert(index);
            }
        }
    }
    for info in env.modules.values().flat_map(|e| e.type_infos.values()) {
        if let Some(layout) = info.ctor_sym.as_ref().and_then(|s| layouts.get_mut(s)) {
            layout.is_struct = info.is_struct;
        }
    }
    layouts
}

/// What an assignment to `.name` does when the receiver has the tag of `ctor`.
#[derive(Debug, Clone)]
enum SetTarget {
    /// Write the cell in the field.
    Cell(Slot),
    /// Write a new structure to the place that holds the receiver.
    Struct(Slot),
    /// Call the setter of a property.
    Setter { slot: Slot, func: String },
}

/// A field of the values of `ctor`. The setter of a property does not use `index`.
#[derive(Debug, Clone)]
struct Slot {
    ctor: String,
    tag: u32,
    arity: usize,
    index: usize,
}

/// A place whose receivers and indexes are computed. They are variables.
enum Place {
    Cell(String),
    /// A value of a module, by the functions that read and write it.
    Value {
        get: String,
        set: String,
    },
    Element {
        array: String,
        index: String,
    },
    Field {
        name: String,
        receiver: String,
        /// The place that holds the receiver, when it may be a structure.
        outer: Option<Box<Place>>,
        targets: Vec<SetTarget>,
    },
    /// The property of a receiver whose type is known.
    Property {
        receiver: String,
        func: String,
    },
}

/// Whether each of `postfixes` is a name or the arguments of a type.
fn is_static_path(postfixes: &[&CstNode]) -> bool {
    postfixes
        .iter()
        .all(|p| p.child_rule("TypeArgsAdj").is_some() || p.child_rule("DotTarget").is_some())
}

/// The variables that a place needs, in the order in which they are computed.
type Computed = Vec<(String, FrontendExpr)>;

fn let_all(computed: Computed, body: FrontendExpr) -> FrontendExpr {
    computed
        .into_iter()
        .rfold(body, |body, (name, value)| let_in(name, value, body))
}

fn unsupported_target(node: &CstNode) -> String {
    let why = format!("unsupported assignment target `{}`", shown_text(node));
    error_at(node, &why)
}

/// The indexes of `e.[i]` or `e.[i, j]`, unless one of them is a slice or counts from the end.
fn plain_indexes(postfix: &CstNode) -> Option<Vec<&CstNode>> {
    let elems = postfix.child_rule("IndexArgs")?.child_rules("IndexElem");
    elems
        .into_iter()
        .map(|elem| {
            let index = elem.child_rule("RangeExpr")?;
            let is_plain =
                ["^", "..", "*"].iter().all(|t| !elem.has_token(t)) && !index.has_token("..");
            is_plain.then_some(index)
        })
        .collect()
}

/// `i` and `j` of `e.[i..j]`.
fn slice_bounds(postfix: &CstNode) -> Option<(&CstNode, &CstNode)> {
    let elems = postfix.child_rule("IndexArgs")?.child_rules("IndexElem");
    let [elem] = elems[..] else {
        return None;
    };
    let range = elem.child_rule("RangeExpr")?;
    match range.child_rules("OrExpr")[..] {
        [first, last] if ["^", "..", "*"].iter().all(|t| !elem.has_token(t)) => Some((first, last)),
        _ => None,
    }
}

impl LowerCtx {
    // The representation of records -----------------------------------------------------

    /// Whether the field `index` of the record `ctor` holds a cell.
    pub(super) fn holds_cell(&self, ctor: &str, index: usize) -> bool {
        self.layouts
            .get(ctor)
            .is_some_and(|l| !l.is_struct && l.mutable.contains(&index))
    }

    /// Which of the `count` fields of the record `ctor` of another module are `mutable`.
    pub(super) fn mutable_fields(&self, ctor: &str, count: usize) -> Vec<bool> {
        let layout = self.layouts.get(ctor);
        (0..count)
            .map(|i| layout.is_some_and(|l| l.mutable.contains(&i)))
            .collect()
    }

    /// `value` as the field `index` of the record `ctor` holds it.
    pub(super) fn stored(&self, ctor: &str, index: usize, value: FrontendExpr) -> FrontendExpr {
        if self.holds_cell(ctor, index) {
            prim(PrimOp::RefNew, vec![value])
        } else {
            value
        }
    }

    /// The bindings and the body of an alternative for `ctor` where the variables `bindings` are
    /// the values of the fields in `body`.
    pub(super) fn read_cells(
        &mut self,
        ctor: &str,
        mut bindings: Vec<String>,
        mut body: FrontendExpr,
    ) -> (Vec<String>, FrontendExpr) {
        for (i, binding) in bindings.iter_mut().enumerate() {
            if self.holds_cell(ctor, i) {
                let cell = self.fresh.fresh("_cell");
                let value = std::mem::replace(binding, cell);
                let read = prim(PrimOp::RefGet, vec![var(&*binding)]);
                body = let_in(value, read, body);
            }
        }
        (bindings, body)
    }

    /// The constructor of the values that `ref` makes, with an item of the type `item`.
    pub(super) fn reference_case(&self, item: &Ty) -> Option<Case> {
        let ctor = qualified_symbol(&ModulePath::from_dotted("__Ref"), &type_key("Ref", 1));
        let found = self.records_with_field("contents");
        let (_, tag, ..) = found.iter().find(|(symbol, ..)| *symbol == ctor)?;
        Some((*tag, ctor, vec![item.clone()]))
    }

    /// `{ A = p; B = q }`. The tag of the value tells which record it is.
    pub(super) fn lower_field_patterns(
        &mut self,
        node: &CstNode,
        fields: &CstNode,
    ) -> Result<Pat, String> {
        let mut found = Vec::new();
        for field in fields.child_rules("FieldPattern") {
            let (Some(path), Some(pat)) =
                (field.child_rule("LongIdent"), field.child_rule("Pattern"))
            else {
                return Err(super::unsupported_pattern(node));
            };
            let path = path.collect_text();
            let name = path.rsplit('.').next().unwrap_or_default().trim();
            found.push((self.records_with_field(name), self.lower_pattern(pat)?));
        }
        let has_all = |ctor: &String| {
            found
                .iter()
                .all(|(records, _)| records.iter().any(|(c, ..)| c == ctor))
        };
        let of_record = |(ctor, tag, arity, index): &(String, u32, usize, usize)| {
            has_all(ctor).then(|| FieldRef {
                ctor: ctor.clone(),
                tag: *tag,
                arity: *arity,
                index: *index,
                mutable: self.holds_cell(ctor, *index),
            })
        };
        let fields: Vec<FieldPat> = found
            .iter()
            .map(|(records, pat)| FieldPat {
                alts: records.iter().filter_map(of_record).collect(),
                cell: false,
                pat: pat.clone(),
            })
            .collect();
        if fields.is_empty() || fields.iter().any(|f| f.alts.is_empty()) {
            return Err(error_at(node, "no record type has all these fields"));
        }
        Ok(Pat::Fields(fields))
    }

    // Properties ------------------------------------------------------------------------

    /// Add the method that sets the property `name` of the type `type_name`, which has `indexes`.
    pub(super) fn register_setter(
        &mut self,
        type_name: &str,
        name: &str,
        indexes: usize,
        is_static: bool,
        info: &mut TypeMemberInfo,
    ) {
        let method = setter_name(name);
        let sym = self.top_sym(&format!("{type_name}.{method}"));
        let arity = indexes + 1;
        self.fn_arities
            .insert(sym.clone(), arity + usize::from(!is_static));
        info.methods.insert(method, (sym, arity, false, is_static));
    }

    /// The methods of `member val name`, whose value is in a field.
    pub(super) fn define_stored_property(
        &mut self,
        info: &TypeMemberInfo,
        name: &str,
        has_setter: bool,
    ) {
        let (Some(ctor), Some(tag)) = (&info.ctor_sym, info.ctor_tag) else {
            return;
        };
        let field = storage_name(name);
        let index = info.ctor_fields.iter().position(|(f, _)| *f == field);
        let (Some(index), Some((get, ..))) = (index, info.methods.get(name)) else {
            return;
        };
        let slot = Slot {
            ctor: ctor.clone(),
            tag,
            arity: info.ctor_fields.len(),
            index,
        };
        let this = self.fresh.fresh("_this");
        let read = self.in_slot(&slot, |field| {
            if has_setter {
                prim(PrimOp::RefGet, vec![field])
            } else {
                field
            }
        });
        let part = self.part_of_class(info, &this);
        let body = case_expr(part, vec![read], None);
        let get = simple_fn(get, true, vec![this], body);
        self.funcs.borrow_mut().push(get);
        if let Some((set, ..)) = info.methods.get(&setter_name(name))
            && has_setter
        {
            let [this, value] = ["_this", "_value"].map(|n| self.fresh.fresh(n));
            let write = self.in_slot(&slot, |cell| prim(PrimOp::RefSet, vec![cell, var(&value)]));
            let part = self.part_of_class(info, &this);
            let body = case_expr(part, vec![write], None);
            let set = simple_fn(set, true, vec![this, value], body);
            self.funcs.borrow_mut().push(set);
        }
    }

    /// The alternative for the constructor of `slot`, where `body` takes the field.
    fn in_slot(
        &mut self,
        slot: &Slot,
        body: impl FnOnce(FrontendExpr) -> FrontendExpr,
    ) -> FrontendAlt {
        self.ctors
            .borrow_mut()
            .register_fixed(slot.ctor.clone(), slot.tag, slot.arity);
        let bindings: Vec<String> = (0..slot.arity).map(|_| self.fresh.fresh("_rf")).collect();
        FrontendAlt {
            tag: slot.tag,
            ctor_name: slot.ctor.clone(),
            body: body(var(&bindings[slot.index])),
            bindings,
        }
    }

    /// The value of the indexes of `e.[i]`: that of `e.[i, j]` is a tuple.
    fn lower_indexes(
        &mut self,
        postfix: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<FrontendExpr>, String> {
        let Some(indexes) = plain_indexes(postfix) else {
            return Ok(None);
        };
        let mut values = Vec::with_capacity(indexes.len());
        for index in indexes {
            values.push(self.lower_range_expr(index, env, scope)?.expr);
        }
        if values.len() == 1 {
            return Ok(values.pop());
        }
        let arity = values.len();
        let (tag, name) = super::tuple_ctor_for_len(arity, &mut self.ctors.borrow_mut());
        Ok(Some(make_con(tag, name, values)))
    }

    /// The method `name` of the type of `receiver` or of its bases, when the type is known.
    fn method_of(&self, receiver: &TypedExpr, name: &str) -> Option<(String, usize)> {
        let info = self.owner_of(receiver.type_name.as_deref()?, name)?;
        let (sym, arity, _, is_static) = info.methods.get(name)?;
        (!is_static).then(|| (sym.clone(), *arity))
    }

    /// `receiver.[i]` when the type of `receiver` has the property `Item`.
    pub(super) fn lower_indexer(
        &mut self,
        receiver: &TypedExpr,
        postfix: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<TypedExpr>, String> {
        if let Some(tname) = receiver.type_name.as_deref()
            && let Some(info) = self.owner_of(tname, "Item")
            && let Some(indexes) = plain_indexes(postfix)
            && indexes.len() == 1
        {
            let idx_te = self.lower_range_expr(indexes[0], env, scope)?;
            if let Some((sym, 1, _, false)) = self.resolve_overload(&info, "Item", &idx_te) {
                let result = self.lookup_ret_type(&sym);
                let call = app(sym, vec![receiver.expr.clone(), idx_te.expr]);
                return Ok(Some(TypedExpr::scalar(call).with_type_name(result)));
            }
        }
        let Some((sym, 1)) = self.method_of(receiver, "Item") else {
            return Ok(None);
        };
        let index = self
            .lower_indexes(postfix, env, scope)?
            .ok_or_else(|| unsupported_expression(postfix))?;
        let result = self.lookup_ret_type(&sym);
        let call = app(sym, vec![receiver.expr.clone(), index]);
        Ok(Some(TypedExpr::scalar(call).with_type_name(result)))
    }

    // Assignments -----------------------------------------------------------------------

    /// `target <- value`. The receivers, the indexes and the value are computed once, in this
    /// order.
    pub(super) fn lower_assignment(
        &mut self,
        target: &CstNode,
        value: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let at = core_of(target);
        if let Some(place) = self.named_place(at, &at.child_rules("PostFix"), env) {
            let value = self.lower_assign_expr(value, env, scope)?.expr;
            let written = self.write_place(target, &place, value);
            return Ok(TypedExpr::scalar(written));
        }
        let postfixes = at.child_rules("PostFix");
        let Some((last, before)) = postfixes.split_last().filter(|_| at.kind == "Atomic") else {
            return Err(unsupported_target(target));
        };
        if last.child_rule("IndexArgs").is_some() {
            return self.assign_index(target, at, before, last, value, env, scope);
        }
        if last.child_rule("DotTarget").is_none() {
            return Err(unsupported_target(target));
        }
        if let Some(set) = self.static_setter(at, env) {
            let value = self.lower_assign_expr(value, env, scope)?.expr;
            return Ok(TypedExpr::scalar(app(set, vec![value])));
        }
        let mut computed = Computed::new();
        let place = self
            .field_place(at, &postfixes, true, &mut computed, env, scope)?
            .ok_or_else(|| unsupported_target(target))?;
        let written = self.fresh.fresh("_written");
        let value = self.lower_assign_expr(value, env, scope)?.expr;
        computed.push((written.clone(), value));
        let write = self.write_place(target, &place, var(&written));
        Ok(TypedExpr::scalar(let_all(computed, write)))
    }

    /// The place that the name of a variable is: a local one, or a value of a module when `at`
    /// with `postfixes` is a path to it.
    fn named_place(
        &self,
        at: &CstNode,
        postfixes: &[&CstNode],
        env: &BTreeMap<String, Binding>,
    ) -> Option<Place> {
        let core = if at.kind == "AtomCore" {
            at
        } else {
            at.child_rule("AtomCore")?
        };
        let base = atomic_base_ident(core)?;
        if let Some(local) = env.get(&base) {
            return match local {
                Binding::MutCell { cell, .. } if postfixes.is_empty() => {
                    Some(Place::Cell(cell.clone()))
                }
                _ => None,
            };
        }
        if !is_static_path(postfixes) {
            return None;
        }
        let path = self.path_of_names(base, postfixes);
        let get = self.resolve_name(&path)?.symbol().to_owned();
        let set = self.value_setter(&path, &get)?;
        Some(Place::Value { get, set })
    }

    /// The setter of the static property `T.P` that `at` is.
    fn static_setter(&self, at: &CstNode, env: &BTreeMap<String, Binding>) -> Option<String> {
        let base = atomic_base_ident(at.child_rule("AtomCore")?)?;
        if env.contains_key(&base) {
            return None;
        }
        let postfixes = at.child_rules("PostFix");
        if !is_static_path(&postfixes) {
            return None;
        }
        let path = self.path_of_names(base, &postfixes);
        let (property, owner) = path.split_last()?;
        // A value of the module hides the type.
        if self
            .resolve_name(owner)
            .is_some_and(|r| !self.is_class_constructor(r.symbol()))
        {
            return None;
        }
        let info = self.lookup_type_info(&owner.join("."))?;
        let (sym, arity, _, is_static) = info.methods.get(&setter_name(property))?;
        (*is_static && *arity == 1).then(|| sym.clone())
    }

    /// `receiver.[i] <- value`, where `before` are the postfixes of the receiver.
    #[allow(clippy::too_many_arguments)]
    fn assign_index(
        &mut self,
        target: &CstNode,
        at: &CstNode,
        before: &[&CstNode],
        last: &CstNode,
        value: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let receiver = self.lower_atomic_to(at, before, env, scope)?;
        let setter = self.method_of(&receiver, &setter_name("Item"));
        let is_unknown = receiver.ty.is_none() && receiver.type_name.is_none();
        let is_array = receiver.is_array;
        let name = self.fresh.fresh("_receiver");
        let mut computed = vec![(name.clone(), receiver.expr)];
        if let Some((first, end)) = slice_bounds(last) {
            if !is_array {
                return Err(unsupported_target(target));
            }
            let mut args = vec![var(name)];
            for bound in [first, end] {
                let bound = self.lower_or_expr(bound, env, scope)?.expr;
                let name = self.fresh.fresh("_bound");
                computed.push((name.clone(), bound));
                args.push(var(name));
            }
            args.push(self.lower_assign_expr(value, env, scope)?.expr);
            let write = app(library("__setSlice"), args);
            return Ok(TypedExpr::scalar(let_all(computed, write)));
        }
        let index = self
            .lower_indexes(last, env, scope)?
            .ok_or_else(|| unsupported_target(target))?;
        let index_name = self.fresh.fresh("_index");
        computed.push((index_name.clone(), index));
        let value = self.lower_assign_expr(value, env, scope)?.expr;
        let args = vec![var(name), var(index_name), value];
        let has_one = single_index(last).is_some();
        let write = if is_array && has_one {
            app(library("__setArrayItem"), args)
        } else if let Some((sym, 2)) = setter {
            app(sym, args)
        } else if !is_unknown || !has_one {
            return Err(unsupported_target(target));
        } else if self.setters("Item").is_empty() {
            app(library("__setArrayItem"), args)
        } else {
            // The value may be an array or an object, and only its type tells which.
            let why = error_at(target, "cannot determine the type for `.[]`");
            stop(&mut self.fresh, &why)
        };
        Ok(TypedExpr::scalar(let_all(computed, write)))
    }

    /// The place of the first `postfixes` of `at`, or `None` when they are not a place.
    fn place(
        &mut self,
        at: &CstNode,
        postfixes: &[&CstNode],
        computed: &mut Computed,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<Place>, String> {
        if let Some(place) = self.named_place(at, postfixes, env) {
            return Ok(Some(place));
        }
        let Some((last, before)) = postfixes.split_last() else {
            return Ok(None);
        };
        if last.child_rule("DotTarget").is_some() {
            return self.field_place(at, postfixes, false, computed, env, scope);
        }
        let Some(index) = single_index(last) else {
            return Ok(None);
        };
        let receiver = self.lower_atomic_to(at, before, env, scope)?;
        if !receiver.is_array {
            return Ok(None);
        }
        let array = self.fresh.fresh("_receiver");
        computed.push((array.clone(), receiver.expr));
        let value = self.lower_range_expr(index, env, scope)?.expr;
        let index = self.fresh.fresh("_index");
        computed.push((index.clone(), value));
        Ok(Some(Place::Element { array, index }))
    }

    /// The place of `receiver.name`, the first `postfixes` of `at`. A property is a place only
    /// when it `is_target`, the whole left side of an assignment.
    fn field_place(
        &mut self,
        at: &CstNode,
        postfixes: &[&CstNode],
        is_target: bool,
        computed: &mut Computed,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<Place>, String> {
        let Some((last, before)) = postfixes.split_last() else {
            return Ok(None);
        };
        let Some(name) = last.child_rule("DotTarget").map(dot_target_name) else {
            return Ok(None);
        };
        let mut targets = self.field_targets(&name);
        if is_target {
            targets.extend(self.setters(&name));
        } else if targets.is_empty() {
            return Ok(None);
        }
        let is_struct = |t: &SetTarget| matches!(t, SetTarget::Struct(_));
        // The computations of a place that turns out not to be one are dropped.
        let mut of_outer = Computed::new();
        let outer = if targets.iter().any(is_struct) {
            self.place(at, before, &mut of_outer, env, scope)?
        } else {
            None
        };
        let receiver = self.fresh.fresh("_receiver");
        if let Some(outer) = &outer {
            computed.append(&mut of_outer);
            let read = self.read_place(outer);
            computed.push((receiver.clone(), read));
        } else {
            let value = self.lower_atomic_to(at, before, env, scope)?;
            if is_target && let Some((func, 1)) = self.method_of(&value, &setter_name(&name)) {
                computed.push((receiver.clone(), value.expr));
                return Ok(Some(Place::Property { receiver, func }));
            }
            if targets.iter().all(is_struct) {
                return Ok(None);
            }
            computed.push((receiver.clone(), value.expr));
        }
        Ok(Some(Place::Field {
            name,
            receiver,
            outer: outer.map(Box::new),
            targets,
        }))
    }

    /// The `mutable` fields `name` of all records.
    fn field_targets(&self, name: &str) -> Vec<SetTarget> {
        self.records_with_field(name)
            .into_iter()
            .filter_map(|(ctor, tag, arity, index)| {
                let layout = self.layouts.get(&ctor)?;
                let is_struct = layout.is_struct;
                layout.mutable.contains(&index).then_some(())?;
                let slot = Slot {
                    ctor,
                    tag,
                    arity,
                    index,
                };
                Some(if is_struct {
                    SetTarget::Struct(slot)
                } else {
                    SetTarget::Cell(slot)
                })
            })
            .collect()
    }

    /// The setters of the property `name` of all types with one constructor.
    fn setters(&self, name: &str) -> Vec<SetTarget> {
        let method = setter_name(name);
        let own = self.type_infos.values().map(|info| {
            let set = info.methods.get(&method);
            (&info.ctor_sym, info.ctor_tag, info.field_count, set)
        });
        let others = self
            .env
            .modules
            .values()
            .flat_map(|e| e.type_infos.values());
        let others = others.map(|info| {
            let set = info.methods.get(&method);
            (&info.ctor_sym, info.ctor_tag, info.field_count, set)
        });
        let mut found: BTreeMap<&String, SetTarget> = BTreeMap::new();
        for (ctor, tag, arity, set) in own.chain(others) {
            if let (Some(ctor), Some(tag), Some((func, _, _, false))) = (ctor, tag, set) {
                let slot = Slot {
                    ctor: ctor.clone(),
                    tag,
                    arity,
                    index: 0,
                };
                let func = func.clone();
                found.insert(ctor, SetTarget::Setter { slot, func });
            }
        }
        found.into_values().collect()
    }

    /// The value in `place`, which has the field that the last step names.
    fn read_place(&mut self, place: &Place) -> FrontendExpr {
        match place {
            Place::Cell(cell) => prim(PrimOp::RefGet, vec![var(cell)]),
            Place::Value { get, .. } => app(get, Vec::new()),
            Place::Element { array, index } => {
                app(library("__arrayItem"), vec![var(array), var(index)])
            }
            Place::Property { receiver, .. } => var(receiver),
            Place::Field {
                name,
                receiver,
                outer,
                ..
            } => {
                let mut alts = Vec::new();
                for (ctor, tag, arity, index) in self.records_with_field(name) {
                    let is_cell = self.holds_cell(&ctor, index);
                    let is_struct = self.layouts.get(&ctor).is_some_and(|l| l.is_struct);
                    let slot = Slot {
                        ctor,
                        tag,
                        arity,
                        index,
                    };
                    let mut alt = self.in_slot(&slot, |field| {
                        if is_cell {
                            prim(PrimOp::RefGet, vec![field])
                        } else {
                            field
                        }
                    });
                    // The place may hold another structure since the receiver was computed.
                    if let Some(outer) = outer
                        && is_struct
                    {
                        let now = self.read_place(outer);
                        let read = std::mem::replace(&mut alt, self.in_slot(&slot, |field| field));
                        alt.body = case_expr(now, vec![read], None);
                    }
                    alts.push(alt);
                }
                case_expr(var(receiver), alts, None)
            }
        }
    }

    /// Write `value` to `place`. It is a variable where `place` is a field. The program stops
    /// where the type of a receiver has no such place.
    fn write_place(
        &mut self,
        target: &CstNode,
        place: &Place,
        value: FrontendExpr,
    ) -> FrontendExpr {
        let (name, receiver, outer, targets) = match place {
            Place::Cell(cell) => return prim(PrimOp::RefSet, vec![var(cell), value]),
            Place::Value { set, .. } => return app(set, vec![value]),
            Place::Element { array, index } => {
                return app(
                    library("__setArrayItem"),
                    vec![var(array), var(index), value],
                );
            }
            Place::Property { receiver, func } => return app(func, vec![var(receiver), value]),
            Place::Field {
                name,
                receiver,
                outer,
                targets,
            } => (name, receiver, outer, targets),
        };
        let mut alts = Vec::with_capacity(targets.len());
        for t in targets {
            let alt = match (t, outer) {
                (SetTarget::Cell(slot), _) => {
                    let value = value.clone();
                    self.in_slot(slot, |cell| prim(PrimOp::RefSet, vec![cell, value]))
                }
                (SetTarget::Setter { slot, func }, _) => FrontendAlt {
                    tag: slot.tag,
                    ctor_name: slot.ctor.clone(),
                    bindings: (0..slot.arity).map(|_| self.fresh.fresh("_rf")).collect(),
                    body: app(func, vec![var(receiver), value.clone()]),
                },
                (SetTarget::Struct(slot), Some(outer)) => {
                    let mut alt = self.in_slot(slot, |_| value.clone());
                    let fields = alt.bindings.iter().enumerate();
                    let fields = fields
                        .map(|(i, f)| {
                            if i == slot.index {
                                value.clone()
                            } else {
                                var(f)
                            }
                        })
                        .collect();
                    let new = self.fresh.fresh("_new");
                    let write = self.write_place(target, outer, var(&new));
                    let made = make_con(slot.tag, slot.ctor.clone(), fields);
                    alt.body = let_in(new, made, write);
                    // The other fields are those of the structure that the place holds now.
                    let now = self.read_place(outer);
                    let body = case_expr(now, vec![alt], None);
                    let mut alt = self.in_slot(slot, |field| field);
                    alt.body = body;
                    alt
                }
                (SetTarget::Struct(_), None) => continue,
            };
            self.ctors.borrow_mut().register_fixed(
                alt.ctor_name.clone(),
                alt.tag,
                alt.bindings.len(),
            );
            alts.push(alt);
        }
        let why = format!("`{name}` of this value cannot be assigned");
        let otherwise = stop(&mut self.fresh, &error_at(target, &why));
        case_expr(var(receiver), alts, Some(otherwise))
    }
}
