//! The labels of the functions of one file: what each name takes, how a call passes its arguments,
//! and where a function with labels may go (ADR 0314).

use super::ctors::{Seen, Variant, Variants, constructor_name};
use super::{
    Binding, LowerCtx, ModRef, RECORD_CTOR, RecordDef, TAG_NONE, TAG_SOME, TypedExpr,
    clean_val_ident, let_names, name_offset, qualified_symbol,
};
use crate::labels::{
    Fill, Fit, Misfit, Names, Plan, Reader, Signature, Vars, fit, plan, written_call,
};
use crate::stdlib;
use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::ir::{call_closure, let_in, make_con, unit, var};
use mimoid_lang_common::labels::{LabelType, ParamLabel, Space};
use mimoid_lang_common::names::{ModuleEntry, ModulePath, NameKind};
use mimoid_lang_common::peghs::{CstNode, Pos};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

type Env = BTreeMap<String, Binding>;
type Scope = BTreeSet<String>;

/// More type names in a row than this are a cycle.
const HOPS_MAX: usize = 32;
/// A type that takes more steps than this is not worth knowing.
const STEPS_MAX: usize = 4096;

/// The types that the lowering of one file has read, one table for all copies of the context.
#[derive(Default)]
pub(super) struct LabelTable {
    /// By the variable of the IR, or the symbol of a local function.
    locals: BTreeMap<String, LabelType>,
    /// Explicitly grounded callback order by function symbol and parameter slot.
    callback_evidence: BTreeMap<String, Vec<bool>>,
    /// Inner type `T` of record fields declared as `T option`.
    option_fields: BTreeMap<String, LabelType>,
    /// Package signature slots for parameters written `(module M : S ...)`, by function symbol.
    param_packages: BTreeMap<String, Vec<Option<Vec<super::packages::Slot>>>>,
    /// By the keys of [`Space::Symbol`] and [`Space::Field`].
    entries: BTreeMap<String, LabelType>,
    types: BTreeMap<(ModulePath, String), LabelType>,
    /// The types that may be a tuple: [`LabelType::Tuple`], or `Unknown` when the declaration does
    /// not say (ADR 0311).
    shapes: BTreeMap<(ModulePath, String), LabelType>,
    pub(super) variants: Variants,
}

/// The number of parts of the type `node` when it is written as a tuple.
fn tuple_len(node: &CstNode) -> Option<usize> {
    let mut node = node;
    loop {
        if node.kind == "ProperTupleType" {
            return Some(1 + node.child_rules("TupleTypeElem").len());
        }
        let mut parts = node.children.iter().filter(|c| !c.is_token);
        let inner = parts.find(|c| !matches!(c.kind.as_str(), "LP" | "RP" | "Attribute"))?;
        if parts.any(|c| !matches!(c.kind.as_str(), "LP" | "RP" | "Attribute")) {
            return None;
        }
        node = inner;
    }
}

impl LabelTable {
    fn add_type(&mut self, module: &ModulePath, name: String, ty: LabelType) {
        // Two types with one name: which one a name means is not known here.
        self.types
            .entry((module.clone(), name))
            .and_modify(|old| {
                if *old != ty {
                    *old = LabelType::Unknown;
                }
            })
            .or_insert(ty);
    }
}

/// The names that an expression with the local variables `env` sees.
struct Here<'a> {
    ctx: &'a LowerCtx,
    env: &'a Env,
    /// How many calls of [`Names::settle`] are inside one another, and how many there were in the
    /// outermost one. The functions of two files may call each other.
    depth: Cell<usize>,
    steps: Cell<usize>,
}

impl<'a> Here<'a> {
    fn new(ctx: &'a LowerCtx, env: &'a Env) -> Self {
        let (depth, steps) = (Cell::new(0), Cell::new(0));
        Self {
            ctx,
            env,
            depth,
            steps,
        }
    }

    fn record_declaration(&self, mut ty: LabelType) -> Option<String> {
        for _ in 0..HOPS_MAX {
            let LabelType::Name {
                space: Space::Type,
                from,
                name,
                ..
            } = ty
            else {
                return None;
            };
            let (module, found) = from.iter().find_map(|module| {
                Some((
                    module,
                    self.ctx
                        .named(Space::Type, std::slice::from_ref(module), &name)?,
                ))
            })?;
            if found != LabelType::Data {
                ty = found;
                continue;
            }
            let symbol = qualified_symbol(module, &format!("{RECORD_CTOR}{name}"));
            let in_own_file = self.ctx.module_path.ancestors().any(|path| path == *module);
            if in_own_file {
                let mut own = self
                    .ctx
                    .records
                    .iter()
                    .filter(|record| record.decl == symbol);
                return (own.next().is_some() && own.next().is_none()).then_some(symbol);
            }
            let records = self.ctx.records_of(module);
            let mut public = records.iter().filter(|record| record.decl == symbol);
            return (public.next().is_some() && public.next().is_none()).then_some(symbol);
        }
        None
    }

    fn follow(&self, ty: LabelType) -> LabelType {
        let mut ty = ty;
        for _ in 0..HOPS_MAX {
            ty = match ty {
                LabelType::Name {
                    space,
                    from,
                    name,
                    or,
                } => match self.ctx.named(space, &from, &name) {
                    Some(found) => found,
                    None if self.ctx.is_collecting() => {
                        return LabelType::Name {
                            space,
                            from,
                            name,
                            or,
                        };
                    }
                    None => *or,
                },
                LabelType::Applied(f, args) => {
                    let sig = Signature::of(&f, self);
                    match sig.end {
                        LabelType::Name { .. } | LabelType::Applied(..) => {
                            return LabelType::Applied(f, args);
                        }
                        _ if sig.params.is_empty() => return LabelType::Unknown,
                        _ => plan(&sig, &args, false).map_or(LabelType::Unknown, |p| p.result),
                    }
                }
                known => return known,
            };
        }
        LabelType::Unknown
    }
}

impl Names for Here<'_> {
    fn local(&self, name: &str) -> Option<LabelType> {
        let binding = self
            .env
            .get(name)
            .cloned()
            .or_else(|| self.ctx.captured_local_binding(name))?;
        let (Binding::Val { var: key, .. } | Binding::LocalFn { sym: key, .. }) = &binding;
        let table = self.ctx.labels.borrow();
        Some(table.locals.get(key).cloned().unwrap_or(LabelType::Unknown))
    }

    fn value(&self, path: &[String]) -> Option<LabelType> {
        if self.ctx.is_package_path(path) {
            self.ctx.package_type(path)
        } else if self.ctx.is_collecting() {
            self.ctx.value_elsewhere(path)
        } else {
            self.ctx.value_here(path)
        }
    }

    fn declared_value(&self, path: &[String]) -> Option<LabelType> {
        let (_, _, home) = self.ctx.find_value(path)?;
        self.ctx.env.declared_labels(&home?, path.last()?).cloned()
    }

    fn earlier_function(&self, name: &str) -> Option<(LabelType, Vec<bool>)> {
        let table = self.ctx.labels.borrow();
        let (sym, ty) = if let Some(binding) = self
            .env
            .get(name)
            .cloned()
            .or_else(|| self.ctx.captured_local_binding(name))
        {
            let Binding::LocalFn { sym, .. } = binding else {
                return None;
            };
            (sym.clone(), table.locals.get(&sym)?)
        } else {
            let (sym, arity, home) = self.ctx.find_value(&[name.to_owned()])?;
            if arity == 0 || home.is_some() {
                return None;
            }
            let ty = table.entries.get(&Space::Symbol.key(&sym))?;
            (sym, ty)
        };
        let evidence = table
            .callback_evidence
            .get(&sym)
            .cloned()
            .unwrap_or_default();
        Some((ty.clone(), evidence))
    }

    fn record_callback_type(&self, labels: &[Vec<String>], slot: usize) -> Option<LabelType> {
        let names: Vec<_> = labels
            .iter()
            .filter_map(|label| label.last().cloned())
            .collect();
        let records = self.ctx.record_types(labels);
        let mut exact = records.iter().filter(|record| record.has_exactly(&names));
        let record = exact.next()?;
        if exact.next().is_some() {
            return None;
        }
        Some(
            self.ctx
                .field_type_in(&labels[slot], std::slice::from_ref(record)),
        )
    }

    fn record_optional_callback_type(
        &self,
        labels: &[Vec<String>],
        slot: usize,
    ) -> Option<LabelType> {
        let names: Vec<_> = labels
            .iter()
            .filter_map(|label| label.last().cloned())
            .collect();
        let records = self.ctx.record_types(labels);
        let mut exact = records.iter().filter(|record| record.has_exactly(&names));
        let record = exact.next()?;
        if exact.next().is_some() {
            return None;
        }
        let name = labels[slot].last()?;
        let key = format!("{}.{name}", record.decl);
        self.ctx.labels.borrow().option_fields.get(&key).cloned()
    }

    fn type_named(&self, path: &[String]) -> LabelType {
        self.ctx.type_named(path)
    }

    fn field(&self, path: &[String]) -> LabelType {
        self.ctx.field_type(path)
    }

    fn projected_field(&self, path: &[String], receiver: LabelType) -> LabelType {
        let Some(name) = path.last().filter(|_| !self.ctx.is_collecting()) else {
            return LabelType::Unknown;
        };
        let records = self.ctx.record_types(&[path.to_vec()]);
        if let Some(decl) = self.record_declaration(receiver)
            && let Some(record) = records.iter().find(|record| record.decl == decl)
        {
            return self.ctx.record_field_type(record, name);
        }
        if let Some((first, rest)) = records.split_first()
            && let first_type = self.ctx.record_field_type(first, name)
            && let Some(decl) = self.record_declaration(first_type.clone())
            && rest.iter().all(|record| {
                self.record_declaration(self.ctx.record_field_type(record, name))
                    .as_ref()
                    == Some(&decl)
            })
        {
            return first_type;
        }
        self.ctx.field_type_in(path, &records)
    }

    fn is_redefined(&self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        if self.ctx.is_collecting() {
            let mut own = self.ctx.frames.iter().skip(1);
            return own.any(|f| f.defs.contains_key(name));
        }
        self.ctx.is_redefined(stdlib::STDLIB, name, self.env)
    }

    fn settle(&self, ty: LabelType) -> LabelType {
        let depth = self.depth.get();
        if depth == 0 {
            self.steps.set(0);
        }
        self.steps.set(self.steps.get() + 1);
        if depth >= HOPS_MAX || self.steps.get() > STEPS_MAX {
            return LabelType::Unknown;
        }
        self.depth.set(depth + 1);
        let settled = self.follow(ty);
        self.depth.set(depth);
        settled
    }
}

/// Compare record-field function types by observable call shape after resolving aliases.
fn field_label_shape(
    here: &Here<'_>,
    ty: &LabelType,
    remaining: usize,
    fuel: &mut usize,
) -> Option<LabelType> {
    let remaining = remaining.checked_sub(1)?;
    *fuel = fuel.checked_sub(1)?;
    let signature = Signature::of(ty, here);
    let end = match signature.end {
        LabelType::Data | LabelType::Tuple(_) | LabelType::Var => signature.end,
        _ => return None,
    };
    if signature.params.is_empty() {
        return Some(end);
    }
    let params = signature
        .params
        .into_iter()
        .map(|(label, ty)| Some((label, field_label_shape(here, &ty, remaining, fuel)?)))
        .collect::<Option<_>>()?;
    Some(LabelType::Fn(params, Box::new(end)))
}

/// The types of the compiler that are not functions.
fn is_predefined_type(name: &str) -> bool {
    matches!(
        name,
        "int"
            | "char"
            | "string"
            | "bytes"
            | "float"
            | "bool"
            | "unit"
            | "exn"
            | "array"
            | "list"
            | "option"
            | "ref"
            | "int32"
            | "int64"
            | "nativeint"
            | "lazy_t"
            | "floatarray"
            | "in_channel"
            | "out_channel"
            | "result"
            | "format"
            | "format4"
            | "format6"
            | "extension_constructor"
            | "iarray"
    )
}

/// The error `text` at `at`.
fn error_at<T>(at: Pos, text: &str) -> Result<T, String> {
    Err(format!("{}:{}: {text}", at.line, at.column))
}

/// How a message names the function `node`: its name, or nothing.
fn function_name(node: &CstNode) -> Option<String> {
    let text = node.collect_text();
    let name = text.trim();
    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '\'' | '.'));
    is_name.then(|| name.to_owned())
}

fn quoted(name: Option<&String>) -> String {
    name.map_or_else(|| "this function".to_owned(), |n| format!("`{n}`"))
}

fn label_text(label: &ParamLabel) -> String {
    match label {
        ParamLabel::Plain => "an argument without a label".to_owned(),
        ParamLabel::Labelled(name) => format!("`~{name}`"),
        ParamLabel::Optional(name) => format!("`?{name}`"),
    }
}

impl LowerCtx {
    /// Whether this context only collects the names of a file: other files are not known yet.
    pub(super) fn is_collecting(&self) -> bool {
        self.env.modules.is_empty()
    }

    /// Whether the code is from the standard library, which is compiled with `-nolabels`.
    pub(super) fn ignores_labels(&self) -> bool {
        self.library_code || stdlib::is_library_index(self.input_index)
    }

    /// Read types where the local variables are `env`.
    pub(super) fn read_labels<T>(&self, env: &Env, read: impl FnOnce(&mut Reader<'_>) -> T) -> T {
        let here = Here::new(self, env);
        read(&mut Reader::new(&here))
    }

    fn signature(&self, ty: &LabelType) -> Signature {
        let env = &Env::new();
        Signature::of(ty, &Here::new(self, env))
    }

    pub(super) fn named(&self, space: Space, from: &[ModulePath], name: &str) -> Option<LabelType> {
        let table = self.labels.borrow();
        if space == Space::Symbol {
            let own = table.entries.get(&space.key(name));
            return own.or_else(|| self.env.symbol_labels(name)).cloned();
        }
        from.iter().find_map(|m| {
            let key = (m.clone(), name.to_owned());
            let own = match space {
                Space::Type => table.types.get(&key),
                Space::Shape => table.shapes.get(&key),
                _ => None,
            };
            own.cloned()
                .or_else(|| self.env.named_labels(space, std::slice::from_ref(m), name))
        })
    }

    fn value_here(&self, path: &[String]) -> Option<LabelType> {
        let name = path.last()?;
        let (sym, _, home) = self.find_value(path)?;
        let declared = home
            .as_ref()
            .and_then(|m| self.env.declared_labels(m, name));
        if let Some(declared) = declared {
            return Some(declared.clone());
        }
        let key = Space::Symbol.key(&sym);
        if let Some(own) = self.labels.borrow().entries.get(&key) {
            return Some(own.clone());
        }
        let is_value = |k: &NameKind| matches!(k, NameKind::Function { .. } | NameKind::Value);
        let found = home.and_then(|m| {
            let n = self.env.lookup_public_kind(&m, name, is_value)?;
            Some(self.env.value_labels(&m, n))
        });
        found
            .or_else(|| self.env.symbol_labels(&sym).cloned())
            .or(Some(LabelType::Unknown))
    }

    /// The value `path`, when the values of other modules are not known yet.
    fn value_elsewhere(&self, path: &[String]) -> Option<LabelType> {
        let (name, qual) = path.split_last()?;
        let named = |from: Vec<ModulePath>, or: LabelType| {
            if from.is_empty() {
                return or;
            }
            LabelType::Name {
                space: Space::Value,
                from,
                name: name.clone(),
                or: Box::new(or),
            }
        };
        if !qual.is_empty() {
            return Some(named(self.modules_named(qual), LabelType::Unknown));
        }
        let mut from = Vec::new();
        for f in self.frames.iter().rev() {
            let def = f
                .defs
                .get(name)
                .and_then(|ds| ds.iter().rev().find(|d| d.0 < f.seen));
            from.extend(
                f.modules
                    .iter()
                    .rev()
                    .filter(|(at, _)| *at < f.seen && def.is_none_or(|d| d.0 < *at))
                    .map(|(_, m)| m.clone()),
            );
            if let Some((_, sym, _)) = def {
                let key = Space::Symbol.key(sym);
                let own = self.labels.borrow().entries.get(&key).cloned();
                let own = own.unwrap_or_else(|| LabelType::Name {
                    space: Space::Symbol,
                    from: Vec::new(),
                    name: sym.clone(),
                    or: Box::new(LabelType::Unknown),
                });
                return Some(named(from, own));
            }
        }
        Some(named(from, LabelType::Unknown))
    }

    /// The modules that are open where this context is, the latest first.
    pub(super) fn open_modules(&self) -> impl Iterator<Item = ModulePath> + '_ {
        let in_frames = self.frames.iter().rev();
        let in_frames = in_frames.flat_map(|f| f.modules.iter().rev().map(|(_, m)| m.clone()));
        self.opens.iter().rev().cloned().chain(in_frames)
    }

    /// The modules that the qualifier `qual` may name, the likeliest first.
    pub(super) fn modules_named(&self, qual: &[String]) -> Vec<ModulePath> {
        let mut out = Vec::new();
        if !self.is_collecting() {
            match self.resolve_module_ref(qual) {
                Some(ModRef::Own) => out.push(self.module_path.clone()),
                Some(ModRef::Input(m)) => out.push(m),
                None => {}
            }
        }
        let inside = |m: &ModulePath, q: &[String]| {
            let mut path = m.clone();
            path.0.extend(q.iter().cloned());
            path
        };
        let aliased = qual.split_first().and_then(|(first, rest)| {
            let target = self.aliases.get(first)?;
            Some(inside(target, rest).0)
        });
        for q in aliased.iter().map(Vec::as_slice).chain([qual]) {
            out.extend(self.module_path.ancestors().map(|m| inside(&m, q)));
            out.extend(self.open_modules().map(|m| inside(&m, q)));
            out.push(ModulePath(q.to_vec()));
        }
        out
    }

    pub(super) fn type_named(&self, path: &[String]) -> LabelType {
        let Some((name, qual)) = path.split_last() else {
            return LabelType::Unknown;
        };
        let from = if qual.is_empty() {
            let own = self.module_path.ancestors();
            own.chain(self.open_modules()).collect()
        } else {
            self.modules_named(qual)
        };
        let or = if qual.is_empty() && is_predefined_type(name) {
            LabelType::Data
        } else {
            LabelType::Unknown
        };
        LabelType::Name {
            space: Space::Type,
            from,
            name: name.clone(),
            or: Box::new(or),
        }
    }

    /// The type of a field when every candidate record has the same label shape.
    pub(super) fn field_type(&self, label: &[String]) -> LabelType {
        if self.is_collecting() {
            return LabelType::Unknown;
        }
        self.field_type_in(label, &self.record_types(&[label.to_vec()]))
    }

    pub(super) fn field_type_in(&self, label: &[String], records: &[RecordDef]) -> LabelType {
        let Some(name) = label.last() else {
            return LabelType::Unknown;
        };
        let mut types = records
            .iter()
            .map(|record| self.record_field_type(record, name));
        let Some(first) = types.next() else {
            return LabelType::Unknown;
        };
        let rest: Vec<_> = types.collect();
        if rest.iter().all(|ty| *ty == first) {
            return first;
        }
        let env = Env::new();
        let here = Here::new(self, &env);
        let shape_of = |ty: &LabelType| {
            let mut fuel = STEPS_MAX;
            field_label_shape(&here, ty, HOPS_MAX, &mut fuel)
        };
        let Some(shape) = shape_of(&first) else {
            return LabelType::Unknown;
        };
        if rest.iter().all(|ty| shape_of(ty).as_ref() == Some(&shape)) {
            shape
        } else {
            LabelType::Unknown
        }
    }

    fn record_field_type(&self, record: &RecordDef, name: &str) -> LabelType {
        let key = Space::Field.key(&format!("{}.{name}", record.decl));
        let own = self.labels.borrow().entries.get(&key).cloned();
        own.or_else(|| self.env.field_labels(&record.decl, name).cloned())
            .unwrap_or(LabelType::Unknown)
    }

    /// Keep the type of the variable or the local function `key` of the IR.
    pub(super) fn note_local(&self, key: &str, ty: Option<&LabelType>) {
        if let Some(ty) = ty.filter(|t| **t != LabelType::Unknown) {
            let mut table = self.labels.borrow_mut();
            table.locals.insert(key.to_owned(), ty.clone());
        }
    }

    pub(super) fn note_callback_evidence(&self, sym: &str, slots: Option<&[bool]>) {
        if let Some(slots) = slots.filter(|slots| slots.contains(&true)) {
            self.labels
                .borrow_mut()
                .callback_evidence
                .insert(sym.to_owned(), slots.to_vec());
        }
    }

    pub(super) fn note_param_packages(&self, sym: &str, sb: &CstNode) {
        if let Some(pkgs) = self.extract_param_packages(sb) {
            self.labels
                .borrow_mut()
                .param_packages
                .insert(sym.to_owned(), pkgs);
        }
    }

    pub(super) fn callee_param_packages(
        &self,
        fn_se: &CstNode,
        env: &Env,
    ) -> Option<Vec<Option<Vec<super::packages::Slot>>>> {
        let path = super::simple_expr_path(fn_se)?;
        let sym = if let [name] = path.as_slice()
            && let Some(Binding::LocalFn { sym, .. }) = env.get(name)
        {
            sym.clone()
        } else if path.len() > 1 || !env.contains_key(&path[0]) {
            self.resolve_value(&path)?.0
        } else {
            return None;
        };
        self.labels.borrow().param_packages.get(&sym).cloned()
    }

    /// Keep the types of the variables of a pattern, which `bound` maps to those of the IR.
    pub(super) fn note_pattern(&self, types: &Vars, bound: &BTreeMap<String, String>) {
        for (name, key) in bound {
            self.note_local(key, types.get(name));
        }
    }

    /// Read the types of the values that a `let` of a module defines. Where other files see
    /// a name, they must see its labels.
    pub(super) fn note_let(&self, lbn: &CstNode) -> Result<(), String> {
        let (vars, evidence) = self.read_labels(&Env::new(), |r| r.let_vars_with_evidence(lbn));
        for (name, at, _) in let_names(lbn) {
            let Some(ty) = vars.get(&name) else {
                continue;
            };
            let sym = self.def_sym(&name, at);
            if !self.is_collecting()
                && !self.ignores_labels()
                && self.signature(ty).has_labels()
                && let Some(seen) = self.env.symbol_labels(&sym)
                && !self.signature(seen).has_labels()
            {
                let start = super::let_binding_bodies(lbn)
                    .into_iter()
                    .filter_map(|b| b.child_rule("ValIdent"))
                    .find(|v| v.span.start.offset == at)
                    .map_or(lbn.span.start, |v| v.span.start);
                return self.lost(start, Some(&name), &self.signature(ty));
            }
            self.note_callback_evidence(&sym, evidence.get(&name).map(Vec::as_slice));
            if let Some(sb) = super::let_binding_bodies(lbn)
                .into_iter()
                .find(|b| {
                    b.child_rule("ValIdent")
                        .is_some_and(|v| v.span.start.offset == at)
                })
                .and_then(|b| b.child_rule("StrictBinding"))
            {
                self.note_param_packages(&sym, sb);
            }
            let mut table = self.labels.borrow_mut();
            table.entries.insert(Space::Symbol.key(&sym), ty.clone());
        }
        Ok(())
    }

    /// Read the type of an `external`.
    pub(super) fn note_primitive(&self, pd: &CstNode) {
        if let (Some(name), Some(ty)) =
            (pd.child_rule("ValIdent"), pd.child_rule("PossiblyPolyType"))
        {
            let ty = self.read_labels(&Env::new(), |r| r.type_of(ty));
            let sym = self.def_sym(&clean_val_ident(name), name_offset(pd));
            let mut table = self.labels.borrow_mut();
            table.entries.insert(Space::Symbol.key(&sym), ty);
        }
    }

    /// Read the types and the fields that a `type` declares.
    pub(super) fn note_types(&self, td: &CstNode) {
        for decl in [td].into_iter().chain(td.child_rules("AndTypeDecl")) {
            let Some(name) = decl.child_rule("Lid") else {
                continue;
            };
            let kind = decl
                .child_rule("TypeKind")
                .and_then(|k| k.child_rule("NonEmptyTypeKind"));
            let part = |k: &str| kind.and_then(|n| n.child_rule(k));
            let fields = part("LabelDecls");
            let is_alias = fields.is_none() && part("ConstructorDecls").is_none();
            let alias = part("CoreType").filter(|_| is_alias);
            let ty = alias.map_or(LabelType::Data, |t| {
                match self.read_labels(&Env::new(), |r| r.type_of(t)) {
                    // `type 'a t = 'a` is what its argument is.
                    LabelType::Var => LabelType::Unknown,
                    ty => ty,
                }
            });
            let name = name.collect_text().trim().to_owned();
            let own = self.variants_of(&name, part("ConstructorDecls"));
            let shape = match (kind, alias.map(tuple_len)) {
                (_, Some(Some(n))) => Some(LabelType::Tuple(n)),
                (Some(k), _) if k.child_rule("DotDot").is_none() => None,
                _ => Some(LabelType::Unknown),
            };
            let mut table = self.labels.borrow_mut();
            table.add_type(&self.module_path, name.clone(), ty);
            if let Some(shape) = shape {
                let key = (self.module_path.clone(), name);
                table.shapes.insert(key, shape);
            }
            for (ctor, variant) in own {
                table.variants.entry(ctor).or_default().push(variant);
            }
            drop(table);
            let fields = fields.map(|f| f.child_rules("LabelDecl"));
            let fields = fields.unwrap_or_default();
            let mut labels: Vec<String> = fields
                .iter()
                .filter_map(|f| Some(f.child_rule("Lid")?.collect_text().trim().to_owned()))
                .collect();
            labels.sort();
            let at = td.span.start.offset;
            let here = |r: &&super::RecordDef| r.at == at && r.home == self.module_path;
            let Some(record) = self
                .records
                .iter()
                .filter(here)
                .find(|r| r.fields == labels)
            else {
                continue;
            };
            for field in fields {
                let (Some(label), Some(ty)) = (
                    field.child_rule("Lid"),
                    field.child_rule("PossiblyPolyTypeNoAttr"),
                ) else {
                    continue;
                };
                let opt_inner = crate::labels::option_content(ty)
                    .map(|inner| self.read_labels(&Env::new(), |r| r.type_of(inner)));
                let ty = self.read_labels(&Env::new(), |r| r.type_of(ty));
                let key = format!("{}.{}", record.decl, label.collect_text().trim());
                let mut table = self.labels.borrow_mut();
                if let Some(inner) = opt_inner {
                    table.option_fields.insert(key.clone(), inner);
                }
                table.entries.insert(Space::Field.key(&key), ty);
            }
        }
    }

    /// The constructors `decls` of the type `of`.
    pub(super) fn variants_of(&self, of: &str, decls: Option<&CstNode>) -> Vec<(String, Variant)> {
        let decls = decls.map(|d| d.child_rules("ConstructorDecl"));
        let read = |decl: &CstNode| {
            let args = decl
                .child_rule("GeneralizedArgs")
                .and_then(|g| g.child_rule("ConstructorArguments"));
            let types = args.map(|a| a.child_rules("AtomicType"));
            let shape = match types.as_deref() {
                Some([ty]) => tuple_len(ty).map_or_else(
                    || self.read_labels(&Env::new(), |r| r.type_of(ty)),
                    LabelType::Tuple,
                ),
                _ => LabelType::Data,
            };
            let variant = Variant {
                module: self.module_path.clone(),
                of: of.to_owned(),
                arity: super::constructor_decl_arity(decl),
                shape,
                seen: if self.ignores_labels() {
                    Seen::Hidden
                } else {
                    Seen::Input
                },
            };
            Some((constructor_name(decl)?, variant))
        };
        decls.into_iter().flatten().filter_map(read).collect()
    }

    /// The constructors and the shapes of the types of `module`, for its entry.
    fn shape_entries(&self, module: &ModulePath) -> BTreeMap<String, LabelType> {
        let table = self.labels.borrow();
        let mut out = BTreeMap::new();
        for (name, all) in &table.variants {
            for v in all.iter().filter(|v| v.module == *module) {
                out.insert(v.key(name, Space::Constructor), v.shape.clone());
            }
        }
        for ((_, name), shape) in table.shapes.iter().filter(|((m, _), _)| m == module) {
            out.insert(Space::Shape.key(name), shape.clone());
        }
        out
    }

    /// The types that the entry of this module holds for other modules. `declared` are those of
    /// its signature.
    pub(super) fn label_entries(&self, declared: Vars) -> BTreeMap<String, LabelType> {
        let table = self.labels.borrow();
        let own_types = table
            .types
            .iter()
            .filter(|((m, _), _)| *m == self.module_path)
            .map(|((_, name), ty)| (Space::Type.key(name), ty.clone()));
        let declared = declared
            .into_iter()
            .map(|(name, ty)| (Space::Value.key(&name), ty));
        let entries = table.entries.clone().into_iter();
        entries
            .chain(own_types)
            .chain(self.shape_entries(&self.module_path))
            .chain(declared)
            .collect()
    }

    /// The types for the entry of a module in an expression, or of the result of a functor.
    pub(super) fn label_entries_of(&self, entry: &ModuleEntry) -> BTreeMap<String, LabelType> {
        let table = self.labels.borrow();
        let symbols: BTreeSet<String> = entry
            .names
            .iter()
            .map(|n| Space::Symbol.key(&n.symbol))
            .collect();
        let values = table.entries.iter();
        let values = values.filter(|(k, _)| k.starts_with('f') || symbols.contains(*k));
        let types = table.types.iter().filter(|((m, _), _)| *m == entry.path);
        values
            .map(|(k, ty)| (k.clone(), ty.clone()))
            .chain(types.map(|((_, name), ty)| (Space::Type.key(name), ty.clone())))
            .chain(self.shape_entries(&entry.path))
            .collect()
    }

    /// How to pass arguments with the labels `args`, which start at `starts`, to the function
    /// `f` of the type `ty`.
    pub(super) fn plan_call(
        &self,
        f: &CstNode,
        ty: &LabelType,
        args: &[ParamLabel],
        starts: &[Pos],
    ) -> Result<Plan, String> {
        let sig = self.signature(ty);
        let by_order = self.ignores_labels();
        let misfit = match plan(&sig, args, by_order) {
            Ok(plan) => return Ok(plan),
            Err(_) if by_order => {
                return Ok(Plan {
                    fills: (0..args.len()).map(Fill::Arg).collect(),
                    rest: Vec::new(),
                    args: vec![LabelType::Unknown; args.len()],
                    result: LabelType::Unknown,
                });
            }
            Err(misfit) => misfit,
        };
        let found = function_name(f);
        let name = quoted(found.as_ref());
        let label = |i: usize| args[i].name().unwrap_or_default();
        match misfit {
            Misfit::LabelsUnknown(i) => {
                let example = found.unwrap_or_else(|| "f".to_owned());
                let text = format!(
                    "the labels of {name} are not known; write its type, as in \
                     `({example} : {}:int -> int)`",
                    label(i)
                );
                error_at(starts[i], &text)
            }
            Misfit::NoParameter(i) => error_at(
                starts[i],
                &format!("{name} has no parameter labeled `{}`", label(i)),
            ),
            Misfit::NotOptional(i) => error_at(
                starts[i],
                &format!(
                    "parameter `{0}` of {name} is not optional; write `~{0}`",
                    label(i)
                ),
            ),
            Misfit::MayReturnFunction => error_at(
                f.span.start,
                &format!("{name} may return a function; write the labels of its arguments"),
            ),
        }
    }

    /// `call` with the arguments that `plan` makes of `args`, whose values are computed once, in
    /// the order written.
    pub(super) fn call_with_plan(
        &mut self,
        plan: &Plan,
        args: Vec<TypedExpr>,
        scope: &Scope,
        call: impl FnOnce(&mut Self, Vec<TypedExpr>) -> Result<TypedExpr, String>,
    ) -> Result<TypedExpr, String> {
        if plan.is_plain() {
            return call(self, args);
        }
        let in_order = plan.is_in_order();
        let mut lets = Vec::new();
        let mut values: Vec<Option<FrontendExpr>> = Vec::with_capacity(args.len());
        for arg in args {
            values.push(Some(if in_order {
                arg.expr
            } else {
                let v = self.fresh.fresh("_la");
                lets.push((v.clone(), arg.expr));
                var(v)
            }));
        }
        let mut take = |i: usize| values[i].take().unwrap_or_else(unit);
        let mut later = Vec::new();
        let mut passed = Vec::with_capacity(plan.fills.len() + plan.rest.len());
        for fill in &plan.fills {
            passed.push(match fill {
                Fill::Arg(i) => take(*i),
                Fill::Some(i) => make_con(TAG_SOME, "Some", vec![take(*i)]),
                Fill::Absent => make_con(TAG_NONE, "None", Vec::new()),
                Fill::Later => {
                    let v = self.fresh.fresh("_lp");
                    later.push(v.clone());
                    var(v)
                }
            });
        }
        passed.extend(plan.rest.iter().map(|i| take(*i)));
        let passed = passed.into_iter().map(TypedExpr::scalar).collect();
        let result = call(self, passed)?;
        let is_float = result.is_float && later.is_empty();
        let body = if later.is_empty() {
            result.expr
        } else {
            let mut inside = scope.clone();
            inside.extend(lets.iter().map(|(v, _)| v.clone()));
            self.lift_closure(later, result.expr, &inside)
        };
        let expr = lets
            .into_iter()
            .rev()
            .fold(body, |body, (v, e)| let_in(v, e, body));
        Ok(TypedExpr { expr, is_float })
    }

    /// `x |> f` (`x` is computed first) and `f @@ x`: the value of `x` for `f`, and the call when
    /// `f` has labels.
    pub(super) fn apply_operand(
        &mut self,
        f: (&CstNode, &TypedExpr),
        x: (&CstNode, TypedExpr),
        x_first: bool,
        env: &Env,
        scope: &Scope,
    ) -> Result<(TypedExpr, Option<TypedExpr>), String> {
        let ty = self.read_labels(env, |r| r.expr(f.0));
        let plan = self.plan_call(f.0, &ty, &[ParamLabel::Plain], &[x.0.span.start])?;
        let arg = self.use_value(x.0, &plan.args[0], x.1, env, scope)?;
        if plan.is_plain() {
            return Ok((arg, None));
        }
        let (fv, xv) = (self.fresh.fresh("_lf"), self.fresh.fresh("_la"));
        let mut inside = scope.clone();
        inside.extend([fv.clone(), xv.clone()]);
        let args = vec![TypedExpr::scalar(var(&xv))];
        let callee = var(&fv);
        let call = self.call_with_plan(&plan, args, &inside, |_, args| {
            let args = args.into_iter().map(|a| a.expr).collect();
            Ok(TypedExpr::scalar(call_closure(callee, args)))
        })?;
        let (f_value, x_value) = (f.1.expr.clone(), arg.expr.clone());
        let expr = if x_first {
            let_in(xv, x_value, let_in(fv, f_value, call.expr))
        } else {
            let_in(fv, f_value, let_in(xv, x_value, call.expr))
        };
        Ok((arg, Some(TypedExpr::scalar(expr))))
    }

    /// The value `t` of `node` for a place of the type `place`: a function with optional
    /// parameters is wrapped when the place takes one without them.
    pub(super) fn use_value(
        &mut self,
        node: &CstNode,
        place: &LabelType,
        t: TypedExpr,
        env: &Env,
        scope: &Scope,
    ) -> Result<TypedExpr, String> {
        if self.ignores_labels() {
            return Ok(t);
        }
        let ty = self.read_labels(env, |r| r.expr(node));
        let (f, place) = (self.signature(&ty), self.signature(place));
        if f.params.is_empty() || (!f.has_labels() && !place.has_labels()) {
            return Ok(t);
        }
        let name = function_name(node);
        let dropped = match fit(&f, &place, &Here::new(self, env)) {
            Fit::Same => return Ok(t),
            Fit::WithoutOptional(dropped) => dropped,
            Fit::Lost => return self.lost(node.span.start, name.as_ref(), &f),
            Fit::Differs(label, wanted) => {
                let text = format!(
                    "{} takes {} where {} is expected",
                    quoted(name.as_ref()),
                    label_text(&label),
                    label_text(&wanted)
                );
                return error_at(node.span.start, &text);
            }
        };
        let fv = self.fresh.fresh("_lf");
        let mut params = Vec::new();
        let mut args = Vec::with_capacity(dropped.len());
        for is_dropped in dropped {
            args.push(if is_dropped {
                make_con(TAG_NONE, "None", Vec::new())
            } else {
                let p = self.fresh.fresh("_lp");
                params.push(p.clone());
                var(p)
            });
        }
        let mut inside = scope.clone();
        inside.insert(fv.clone());
        let body = call_closure(var(&fv), args);
        let wrapped = self.lift_closure(params, body, &inside);
        Ok(TypedExpr::scalar(let_in(fv, t.expr, wrapped)))
    }

    /// The error for a function with labels in a place that does not know them.
    fn lost<T>(&self, at: Pos, name: Option<&String>, f: &Signature) -> Result<T, String> {
        let (params, args) = written_call(f);
        let has_labelled = f
            .params
            .iter()
            .any(|(l, _)| matches!(l, ParamLabel::Labelled(_)));
        let shown = quoted(name);
        let problem = if has_labelled {
            format!("the labels of {shown} are lost here")
        } else {
            format!("{shown} has optional parameters")
        };
        let advice = match name {
            Some(name) if !params.is_empty() => {
                format!("; write `fun {params} -> {name} {args}`")
            }
            _ => String::new(),
        };
        error_at(at, &format!("{problem}{advice}"))
    }

    /// The operands of `op`, for the parameters that `op` has when the program defines it.
    pub(super) fn operands(
        &mut self,
        op: &str,
        lhs: (&CstNode, TypedExpr),
        rhs: (&CstNode, TypedExpr),
        env: &Env,
        scope: &Scope,
    ) -> Result<(TypedExpr, TypedExpr), String> {
        let here = Here::new(self, env);
        let name = format!("({op})");
        if matches!(op, "|>" | "@@") && !here.is_redefined(&name) {
            // `apply_operand` checks these.
            return Ok((lhs.1, rhs.1));
        }
        let ty = here
            .local(&name)
            .or_else(|| here.value(std::slice::from_ref(&name)))
            .unwrap_or(LabelType::Unknown);
        let sig = self.signature(&ty);
        let place = |i: usize| {
            let param = sig.params.get(i).filter(|(l, _)| *l == ParamLabel::Plain);
            param.map_or(LabelType::Unknown, |(_, ty)| ty.clone())
        };
        let l = self.use_value(lhs.0, &place(0), lhs.1, env, scope)?;
        let r = self.use_value(rhs.0, &place(1), rhs.1, env, scope)?;
        Ok((l, r))
    }

    /// [`LowerCtx::use_value`] where an annotation may give the type `declared`. Without one, the
    /// name or the result has the type of the value.
    pub(super) fn use_declared(
        &mut self,
        node: &CstNode,
        declared: &LabelType,
        t: TypedExpr,
        env: &Env,
        scope: &Scope,
    ) -> Result<TypedExpr, String> {
        let sig = self.signature(declared);
        if sig.params.is_empty() && sig.end == LabelType::Unknown {
            return Ok(t);
        }
        self.use_value(node, declared, t, env, scope)
    }

    /// The value `t` of `node` for the name or the pattern of the binding `b`.
    pub(super) fn use_bound(
        &mut self,
        b: &CstNode,
        node: &CstNode,
        t: TypedExpr,
        env: &Env,
        scope: &Scope,
    ) -> Result<TypedExpr, String> {
        if b.child_rule("ValIdent").is_some() {
            let declared = self.read_labels(env, |r| r.declared(b));
            return self.use_declared(node, &declared, t, env, scope);
        }
        let pattern = b.child_rule("Pattern");
        let pattern = pattern.or_else(|| b.child_rule("SimplePattern"));
        if pattern.is_some_and(|p| p.collect_text().trim() == "_") {
            return Ok(t);
        }
        let place = pattern.map_or(LabelType::Unknown, |p| {
            self.read_labels(env, |r| r.pattern_type(p))
        });
        self.use_value(node, &place, t, env, scope)
    }

    /// The type that the type expression `node` writes.
    pub(super) fn type_at(&self, node: &CstNode, env: &Env) -> LabelType {
        self.read_labels(env, |r| r.type_of(node))
    }
}

/// The labels of the values of one module, by their names.
type ModuleLabels = (ModulePath, BTreeMap<String, LabelType>);

/// The types that the `.mli` `text` of the library module `top` declares: those of the values of
/// each module in it, by the keys of [`Space::Value`]. A functor counts as the module of its
/// result.
#[cfg(test)]
pub(crate) fn signature_labels(
    top: &ModulePath,
    text: &str,
    input_index: usize,
) -> Result<Vec<ModuleLabels>, String> {
    Ok(labels_from_signature(
        top,
        &parse_signature(text)?,
        input_index,
    ))
}

pub(super) fn parse_signature(text: &str) -> Result<CstNode, String> {
    use mimoid_lang_common::peghs::PeghsGrammar;
    static GRAMMAR: std::sync::OnceLock<PeghsGrammar> = std::sync::OnceLock::new();
    let grammar = GRAMMAR.get_or_init(|| {
        PeghsGrammar::load(super::OCAML_GRAMMAR, Some("Interface")).expect("the grammar loads")
    });
    Ok(grammar.parse_cst(text, super::OCAML_TRIVIA)?.cst)
}

pub(super) fn labels_from_signature(
    top: &ModulePath,
    cst: &CstNode,
    input_index: usize,
) -> Vec<ModuleLabels> {
    let mut out = Vec::new();
    if let Some(signature) = cst.child_rule("Signature") {
        read_signature(top, signature, input_index, &mut out);
    }
    out
}

fn read_signature(
    module: &ModulePath,
    signature: &CstNode,
    input_index: usize,
    out: &mut Vec<(ModulePath, BTreeMap<String, LabelType>)>,
) {
    use std::rc::Rc;
    let env = Rc::new(mimoid_lang_common::names::NameEnv::default());
    let mut ctx = LowerCtx::new(module.clone(), input_index, env);
    ctx.frames = super::root_frames(module);
    let elements = signature.child_rules("SignatureElement");
    let items = elements
        .into_iter()
        .filter_map(|e| e.child_rule("SignatureItem"));
    let items: Vec<&CstNode> = items.collect();
    let mut labels = BTreeMap::new();
    for item in &items {
        for types in item.child_rules("TypeDecls") {
            for decl in [types].into_iter().chain(types.child_rules("AndTypeDecl")) {
                let decls = decl
                    .child_rule("TypeKind")
                    .and_then(|k| k.child_rule("NonEmptyTypeKind"))
                    .and_then(|k| k.child_rule("ConstructorDecls"));
                let of = decl.child_rule("Lid").map(CstNode::collect_text);
                let of = of.unwrap_or_default();
                for (name, v) in ctx.variants_of(of.trim(), decls) {
                    labels.insert(v.key(&name, Space::Exposed), LabelType::Unknown);
                }
            }
        }
        let value = item.child_rule("ValueDescription");
        if let Some(value) = value.or_else(|| item.child_rule("PrimitiveDecl"))
            && let (Some(name), Some(ty)) = (
                value.child_rule("ValIdent"),
                value.child_rule("PossiblyPolyType"),
            )
        {
            let ty = ctx.read_labels(&Env::new(), |r| r.type_of(ty));
            let key = Space::Value.key(&clean_val_ident(name));
            labels.insert(key, without_plain_functions(ty));
        }
    }
    out.push((module.clone(), labels));
    for decl in items.iter().filter_map(|i| i.child_rule("ModuleDecl")) {
        let (Some(name), Some(body)) = (
            decl.child_rule("ModuleName"),
            decl.child_rule("ModuleDeclBody"),
        ) else {
            continue;
        };
        let named = |name: &str| {
            let mut types = items.iter().filter_map(|i| i.child_rule("ModuleTypeDecl"));
            types.find_map(|t| {
                let own = t.child_rule("Ident")?.collect_text();
                signature_of(t).filter(|_| own.trim() == name)
            })
        };
        if let Some(body) = signature_of(body).or_else(|| named(&result_name(body)?)) {
            let inner = module.child(name.collect_text().trim());
            read_signature(&inner, body, input_index, out);
        }
    }
}

/// The signature that a module type writes, after the parameters of a functor.
fn signature_of(node: &CstNode) -> Option<&CstNode> {
    let inside = [
        "ModuleDeclBody",
        "ModuleType",
        "ModuleTypeWith",
        "Signature",
    ];
    let last = node
        .children
        .iter()
        .rfind(|c| inside.contains(&c.kind.as_str()))?;
    if last.kind == "Signature" {
        return Some(last);
    }
    signature_of(last)
}

/// The name of the module type that a declaration ends with.
fn result_name(node: &CstNode) -> Option<String> {
    if let Some(name) = node.child_rule("MtyLongident") {
        return Some(name.collect_text().trim().to_owned());
    }
    let inside = ["ModuleDeclBody", "ModuleType", "ModuleTypeWith"];
    let last = node
        .children
        .iter()
        .rfind(|c| inside.contains(&c.kind.as_str()))?;
    result_name(last)
}

/// `ty` where a parameter whose type is a function without labels is not known. A function with
/// labels is an error there: the lowering has no types to say that OCaml would drop them.
fn without_plain_functions(ty: LabelType) -> LabelType {
    let LabelType::Fn(mut params, end) = ty else {
        return ty;
    };
    for (_, param) in &mut params {
        if let LabelType::Fn(inner, _) = param
            && inner.iter().all(|(label, _)| *label == ParamLabel::Plain)
        {
            *param = LabelType::Unknown;
        }
    }
    LabelType::Fn(params, end)
}
