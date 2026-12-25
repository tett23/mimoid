//! What the declarations of a program say about types, and the walk over them (ADR 0305, 2).

use super::infer::{ANONYMOUS, Frame, Infer, Local, Owner, maker_of};
use super::{extract_type_params_and_bounds, parse_scala_type, parse_type_text};
use crate::classes::{BY_NAME, ClassKind, parent_constr_apps};
use crate::lower::{
    class_ctor, enum_cases, extension_methods_of, has_kw, is_by_name, node_id_text,
    packaging_block, patdef_bound_names, stat_has_keyword, template_self_alias, template_stats,
    template_stats_from_body_container,
};
use crate::lower::{extract_def_implicit_params, extract_given_info};
use crate::typeck::infer::parameters_of;
use mimoid_lang_common::infer::is_determined;
use mimoid_lang_common::ir::ctor_hash;
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The type of the values of a parameter of the type `ty`, and whether it is given by name.
pub(super) fn by_name(ty: Ty) -> (Ty, bool) {
    match ty {
        Ty::App(head, value) if head.head_con() == Some(BY_NAME) => (*value, true),
        ty => (ty, false),
    }
}

/// The type of a definition: a function of its parameter lists, or a value without lists.
#[derive(Debug, Clone, Default)]
pub(super) struct Sig {
    /// Names the type of the body in [`Decls::results`] when the type is not written.
    pub key: String,
    /// Whether a class can override the method.
    pub is_virtual: bool,
    /// Whether the context gives arguments, whose types are not known here.
    pub takes_givens: bool,
    /// The type arguments of the receiver.
    pub known: BTreeMap<String, Ty>,
    pub tparams: Vec<String>,
    /// The types that type parameters extend: `A` in `[B >: A]`.
    pub lower: Vec<(String, Ty)>,
    /// The parameter lists that a call gives.
    pub lists: Vec<Vec<Ty>>,
    /// Whether a parameter has a default argument.
    pub has_default: bool,
    /// The written type of the result.
    pub ret: Option<Ty>,
}

impl Sig {
    pub fn value(key: String, ret: Option<Ty>) -> Self {
        Self {
            key,
            ret,
            ..Self::default()
        }
    }

    pub fn function(params: Vec<Ty>, ret: Ty) -> Self {
        Self {
            lists: vec![params],
            ret: Some(ret),
            ..Self::default()
        }
    }

    /// Whether a parameter takes its argument by name.
    pub fn has_by_name(&self) -> bool {
        let mut params = self.lists.iter().flatten();
        params.any(|t| by_name(t.clone()).1)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Class {
    pub kind: ClassKind,
    pub params: Vec<String>,
    pub parents: Vec<Ty>,
    /// The members of a class. `None` for an overloaded one.
    pub members: BTreeMap<String, Option<Sig>>,
    /// The module whose definitions are the members of an object.
    pub module: Option<ModulePath>,
    pub ctor: Sig,
    pub case_object: bool,
    /// The constructors of the values of a `case class` or an `enum`.
    pub cases: Vec<Case>,
}

#[derive(Debug, Clone)]
pub(super) struct Case {
    pub name: String,
    pub symbol: String,
    pub tag: u32,
    pub fields: Vec<(String, Ty)>,
}

impl Class {
    fn new(kind: ClassKind, params: Vec<String>, parents: Vec<Ty>) -> Self {
        Self {
            kind,
            params,
            parents,
            members: BTreeMap::new(),
            module: None,
            ctor: Sig::default(),
            case_object: false,
            cases: Vec::new(),
        }
    }

    /// The type of the instances whose type arguments are the parameters.
    pub fn own_type(&self, symbol: &str) -> Ty {
        let args = self.params.iter().map(|p| Ty::var(p)).collect();
        Ty::apps(Ty::con(symbol), args)
    }

    fn add(&mut self, name: String, sig: Sig) {
        self.members
            .entry(name)
            .and_modify(|m| *m = None)
            .or_insert(Some(sig));
    }
}

/// The name of the type of the object with this symbol. A class can have the same symbol.
pub(crate) fn object_type(symbol: &str) -> String {
    format!("{symbol}$")
}

/// An extension method.
#[derive(Debug, Clone)]
pub(super) struct Extension {
    pub name: String,
    pub receiver: Ty,
    pub sig: Sig,
}

#[derive(Debug, Default)]
pub(super) struct Decls {
    /// The types that `type A[B] = C` names: the parameters and the type.
    pub aliases: BTreeMap<String, (Vec<String>, Ty)>,
    /// The definitions of packages and objects, and the constructors, by symbol.
    pub defs: BTreeMap<String, Sig>,
    /// The classes by symbol, and the objects by [`object_type`].
    pub classes: BTreeMap<String, Class>,
    pub extensions: Vec<Extension>,
    /// The names of the functions with a parameter that takes its argument by name.
    pub by_name: BTreeSet<String>,
    /// The names of the methods with a default argument, which a method that overrides one has too.
    pub with_default: BTreeSet<String>,
    /// The types of the bodies whose definitions do not write them.
    pub results: BTreeMap<String, Ty>,
}

/// The head of a definition with its body.
struct Def<'c> {
    sig: Sig,
    params: Vec<(String, Ty)>,
    body: Option<&'c CstNode>,
}

impl Infer {
    /// Read the declarations of a package, or infer their bodies. The walk is the same for
    /// both, so that they see the same scopes.
    pub(super) fn package(&mut self, stats: &[&CstNode]) {
        let imports = self.ctx.imports.len();
        for stat in stats {
            if let Some(pkg) = stat.child_rule("Packaging") {
                if let Some(obj) = pkg.child_rule("ObjectDef") {
                    self.object(obj, false);
                } else if let Some((path, body)) = packaging_block(&self.ctx.module_path, pkg) {
                    let outer = self.ctx.enter_module(path, true);
                    self.package(&body);
                    self.ctx.leave_module(outer);
                }
            } else {
                self.statement(stat, None);
            }
        }
        self.ctx.imports.truncate(imports);
    }

    /// A definition in a package or an object, or in the class `owner`.
    fn statement(&mut self, stat: &CstNode, owner: Option<&str>) {
        if let Some(import) = stat.child_rule("Import") {
            // The lowering reports an import that it cannot resolve.
            let _ = self.ctx.push_import(import);
        } else if let Some(ext) = stat.child_rule("Extension") {
            if !self.naming {
                self.extension(ext);
            }
        } else if let Some(def) = stat.child_rule("Def") {
            match def.child_rule("TmplDef") {
                Some(tmpl) => {
                    self.template(tmpl);
                    let class = tmpl.child_rule("ClassDef");
                    if self.collecting
                        && !self.naming
                        && stat_has_keyword(stat, "implicit")
                        && let Some(class) = class
                    {
                        self.implicit_class(class);
                    }
                }
                None => {
                    self.definition(def, owner);
                    if !self.naming && stat_has_keyword(stat, "final") {
                        self.constant(def, owner);
                    }
                }
            }
        }
    }

    fn template(&mut self, tmpl: &CstNode) {
        if let Some(obj) = tmpl.child_rule("ObjectDef") {
            self.object(obj, has_kw(tmpl, "case"));
        } else if let Some(class) = tmpl.child_rule("ClassDef") {
            let kind = if has_kw(tmpl, "case") {
                ClassKind::CaseClass
            } else if has_kw(tmpl, "trait") {
                ClassKind::Trait
            } else {
                ClassKind::Class
            };
            self.class(class, kind);
        } else if let Some(def) = tmpl.child_rule("EnumDef") {
            self.class(def, ClassKind::Enum);
        } else if let Some(given) = tmpl.child_rule("GivenDef")
            && !self.collecting
        {
            self.given(given);
        }
    }

    /// Note a `final val` without a type whose value is a constant.
    fn constant(&mut self, def: &CstNode, owner: Option<&str>) {
        let pd = def.child_rule("PatDef");
        if let Some(pd) = pd.filter(|pd| pd.child_rule("Type").is_none())
            && let Some(body) = pd.child_rule("Body")
            && self.is_int_constant(body)
        {
            for name in patdef_bound_names(pd) {
                self.changed |= self.constants.insert(self.key(owner, &name));
            }
        }
    }

    /// `type A[B] = C`
    fn type_definition(&mut self, node: &CstNode, owner: Option<&str>) {
        let (Some(name), Some(ty)) = (node.child_rule("Id"), node.child_rule("Type")) else {
            return;
        };
        let name = node_id_text(name);
        let clauses = node.child_rules("HkTypeParamClause");
        let params: Vec<String> = (clauses.iter())
            .flat_map(|c| c.find_all("HkTypeParam"))
            .filter_map(|p| p.child_rule("Id"))
            .map(node_id_text)
            .collect();
        let symbol = owner.map_or_else(
            || qualified_symbol(&self.ctx.module_path, &name),
            |class| format!("{class}__{name}"),
        );
        let saved = self.ctx.current_type_params.clone();
        self.ctx.current_type_params.extend(params.iter().cloned());
        let ty = self.parse(ty);
        self.ctx.current_type_params = saved;
        self.decls.aliases.insert(symbol, (params, ty));
    }

    fn definition(&mut self, def: &CstNode, owner: Option<&str>) {
        if self.naming {
            if let Some(def) = def.child_rule("TypeDef") {
                self.type_definition(def, owner);
            }
            return;
        }
        if let Some(dd) = def.child_rule("DefDef") {
            let Some(name) = dd.child_rule("Id").map(node_id_text) else {
                return;
            };
            let key = self.key(owner, &name);
            if self.collecting {
                let saved = self.ctx.push_def_type_params(dd);
                let mut sig = self.head(dd, key).sig;
                sig.is_virtual = self.is_virtual(owner);
                self.ctx.current_type_params = saved;
                self.declare(owner, name, sig);
            } else {
                let is_virtual = self.is_virtual(owner);
                let overridden = is_virtual.then(|| key.clone());
                self.def_body(dd, key, is_virtual, overridden);
            }
            return;
        }
        let Some(pd) = def.child_rule("PatDef") else {
            return;
        };
        if self.collecting {
            let written = pd.child_rule("Type").map(|t| self.parse(t));
            for name in patdef_bound_names(pd) {
                let sig = Sig::value(self.key(owner, &name), written.clone());
                self.declare(owner, name, sig);
            }
            return;
        }
        let inherited = match (owner, &patdef_bound_names(pd)[..]) {
            (Some(_), [name]) if pd.child_rule("Type").is_none() => {
                let key = self.key(owner, name);
                self.inherited(&key, &key)
            }
            _ => None,
        };
        for (name, ty) in self.value_definition_as(pd, inherited.as_ref()) {
            let key = self.key(owner, &name);
            self.set_result(key, &ty);
        }
    }

    /// The type of the member `overridden` for the definition `own` that overrides it.
    fn inherited(&self, overridden: &str, own: &str) -> Option<Ty> {
        let (class, name) = overridden.split_once('#')?;
        let class = self.own_type(class);
        let mut classes = self.ancestors(&class);
        if overridden != own {
            classes.insert(0, class);
        }
        let sig = classes.iter().find_map(|c| self.own_member(c, name))?;
        let ty = self.result_of(&sig);
        (sig.tparams.is_empty() && is_determined(&ty)).then_some(ty)
    }

    /// Whether a method of the class `owner` can be overridden.
    fn is_virtual(&self, owner: Option<&str>) -> bool {
        let class = owner.and_then(|o| self.decls.classes.get(o));
        class.is_some_and(|c| matches!(c.kind, ClassKind::Class | ClassKind::Trait))
    }

    /// The name of a definition in [`Decls::results`].
    fn key(&self, owner: Option<&str>, name: &str) -> String {
        match owner {
            Some(class) => format!("{class}#{name}"),
            None => qualified_symbol(&self.ctx.module_path, name),
        }
    }

    fn declare(&mut self, owner: Option<&str>, name: String, sig: Sig) {
        if owner.is_some() && sig.has_default {
            self.decls.with_default.insert(name.clone());
        }
        if sig.has_by_name() {
            self.decls.by_name.insert(name.clone());
        }
        match owner {
            Some(class) => {
                if let Some(class) = self.decls.classes.get_mut(class) {
                    class.add(name, sig);
                }
            }
            None => {
                self.decls.defs.insert(sig.key.clone(), sig);
            }
        }
    }

    fn set_result(&mut self, key: String, ty: &Ty) {
        let ty = self.settled(ty);
        if self.decls.results.get(&key) != Some(&ty) {
            self.changed = true;
            self.decls.results.insert(key, ty);
        }
    }

    /// The name and the type of a `Param`, whose type has [`BY_NAME`] around it if its argument is
    /// given by name.
    fn param(&self, param: &CstNode) -> (String, Ty) {
        let name = param.child_rule("Id").map(node_id_text).unwrap_or_default();
        let ty = param.child_rule("ParamType").map_or(Ty::Undetermined, |t| {
            // `A*` is a sequence, which the lowering does not make.
            if t.collect_text().trim_end().ends_with('*') {
                Ty::Undetermined
            } else {
                self.parse(t)
            }
        });
        let is_named = param.child_rule("ParamType").is_some_and(is_by_name);
        let ty = if is_named {
            Ty::app(Ty::con(BY_NAME), ty)
        } else {
            ty
        };
        (name, ty)
    }

    /// Read the head of `dd`, whose type parameters are in scope.
    fn head<'c>(&self, dd: &'c CstNode, key: String) -> Def<'c> {
        let mut sig = Sig {
            key,
            ret: dd.child_rule("Type").map(|t| self.parse(t)),
            has_default: dd.child_rule("DefParamClauses").is_some_and(has_default),
            takes_givens: !extract_def_implicit_params(dd).is_empty(),
            ..Sig::default()
        };
        let mut params = Vec::new();
        if let Some(clauses) = dd.child_rule("DefParamClauses") {
            for clause in clauses.child_rules("DefTypeParamClause") {
                sig.tparams.extend(extract_type_params_and_bounds(clause).0);
                sig.lower.extend(self.lower_bounds(clause));
            }
            for clause in clauses.child_rules("DefTermClause") {
                let list: Vec<_> = clause
                    .find_all("DefTermParam")
                    .into_iter()
                    .filter_map(|p| p.child_rule("Param"))
                    .map(|p| self.param(p))
                    .collect();
                if !has_kw(clause, "using") && !has_kw(clause, "implicit") {
                    sig.lists
                        .push(list.iter().map(|(_, t)| t.clone()).collect());
                }
                params.extend(list);
            }
        }
        Def {
            sig,
            params,
            body: dd.child_rule("Body"),
        }
    }

    fn lower_bounds(&self, clause: &CstNode) -> Vec<(String, Ty)> {
        let bound = |param: &CstNode| {
            let name = node_id_text(param.child_rule("Id")?);
            let bounds = param.find_all("TypeBounds").first()?.collect_text();
            let lower = bounds.trim().strip_prefix(">:")?;
            let lower = lower.split("<:").next()?;
            let ty = parse_type_text(lower, &self.ctx.current_type_params);
            Some((name, self.canonical(&ty)))
        };
        let params = clause.find_all("DefTypeParam");
        params.into_iter().filter_map(bound).collect()
    }

    /// `overridden` is the method that a class can override with this one.
    fn def_body(
        &mut self,
        dd: &CstNode,
        key: String,
        is_virtual: bool,
        overridden: Option<String>,
    ) {
        let saved = self.ctx.push_def_type_params(dd);
        let mut def = self.head(dd, key);
        def.sig.is_virtual = is_virtual;
        self.def_with(def, overridden);
        self.ctx.current_type_params = saved;
    }

    fn def_with(&mut self, def: Def, overridden: Option<String>) {
        let Some(body) = def.body else {
            return;
        };
        // The type of the method that this one overrides, for one without a written type.
        let inherited = (overridden.as_deref())
            .filter(|_| def.sig.ret.is_none() && def.sig.tparams.is_empty())
            .and_then(|key| self.inherited(key, &def.sig.key));
        self.owners.push(Owner::Def {
            key: def.sig.key.clone(),
            params: def.sig.tparams.clone(),
            overridden,
        });
        let locals = (def.params.into_iter()).map(|(n, t)| (n, Local::Value(by_name(t).0)));
        self.frames.push(Frame::Locals(locals.collect()));
        let outer = std::mem::replace(&mut self.result, def.sig.ret.clone());
        let ty = self.body(body, def.sig.ret.as_ref().or(inherited.as_ref()));
        self.result = outer;
        self.frames.pop();
        self.owners.pop();
        if def.sig.ret.is_none() {
            self.set_result(def.sig.key, &ty);
        }
    }

    /// The `def`s among the statements of a block see each other.
    pub(super) fn declare_local_defs(&mut self, stats: &[&CstNode]) {
        for stat in stats {
            if let Some(dd) = stat.child_rule("Def").and_then(|d| d.child_rule("DefDef"))
                && let Some(name) = dd.child_rule("Id").map(node_id_text)
            {
                let saved = self.ctx.push_def_type_params(dd);
                let sig = self.head(dd, self.local_key(dd)).sig;
                self.ctx.current_type_params = saved;
                self.bind(name, Local::Def(sig));
            }
        }
    }

    pub(super) fn local_def(&mut self, dd: &CstNode) {
        let key = self.local_key(dd);
        self.def_body(dd, key, false, None);
    }

    fn own_type(&self, class: &str) -> Ty {
        let own = self.decls.classes.get(class).map(|c| c.own_type(class));
        own.unwrap_or_else(|| Ty::con(class))
    }

    fn local_key(&self, node: &CstNode) -> String {
        format!("{}@{}", self.ctx.input_index, node.span.start.offset)
    }

    /// The parameter lists of a constructor that a call gives.
    fn class_params(&self, constr: Option<&CstNode>) -> Vec<Vec<(String, Ty)>> {
        let clauses = constr.and_then(|c| c.child_rule("ClsParamClauses"));
        clauses
            .map_or_else(Vec::new, |c| c.child_rules("ClsParamClause"))
            .into_iter()
            .filter(|c| !has_kw(c, "using") && !has_kw(c, "implicit"))
            .map(|c| {
                c.find_all("ClsParam")
                    .into_iter()
                    .filter_map(|p| p.child_rule("Param"))
                    .map(|p| self.param(p))
                    .collect()
            })
            .collect()
    }

    fn parents(&self, node: &CstNode) -> Vec<Ty> {
        parent_constr_apps(node)
            .into_iter()
            .filter_map(|(app, _)| app.child_rule("SimpleType1"))
            .map(|t| self.parse(t))
            .collect()
    }

    fn class(&mut self, node: &CstNode, kind: ClassKind) {
        let Some((symbol, name, _)) = class_ctor(&self.ctx.module_path, node) else {
            return;
        };
        let own_name = name.clone();
        let constr = node.child_rule("ClassConstr");
        let params = extract_class_params(constr);
        let saved = self.ctx.current_type_params.clone();
        self.ctx.current_type_params.extend(params.iter().cloned());
        if self.collecting && !self.naming {
            let lists = self.class_params(constr);
            let mut class = Class::new(kind, params, self.parents(node));
            let own = class.own_type(&symbol);
            class.ctor = constructor(&class.params, &lists, own.clone());
            class.ctor.has_default = constr.is_some_and(has_default);
            if class.ctor.has_by_name() {
                self.decls.by_name.insert(name.clone());
            }
            for (field, ty) in lists.iter().flatten() {
                let ty = by_name(ty.clone()).0;
                class.add(field.clone(), Sig::value(String::new(), Some(ty)));
            }
            if kind == ClassKind::CaseClass {
                self.decls.defs.insert(symbol.clone(), class.ctor.clone());
                class.cases.push(Case {
                    name,
                    symbol: symbol.clone(),
                    tag: ctor_hash(&symbol),
                    fields: lists.concat(),
                });
            } else if kind == ClassKind::Class {
                // `A(…)` makes an instance as `new A(…)` does.
                let mut maker = class.ctor.clone();
                maker.key = maker_of(&symbol);
                self.decls.defs.insert(maker.key.clone(), maker);
            } else if kind == ClassKind::Enum {
                class.cases = self.enum_constructors(node, &class.params, &own);
            }
            self.decls.classes.insert(symbol.clone(), class);
        }
        let imports = self.ctx.imports.len();
        let depth = self.frames.len();
        self.frames.push(Frame::Class(self.own_type(&symbol)));
        let params = extract_class_params(constr);
        self.owners.push(match kind {
            ClassKind::CaseClass | ClassKind::Enum => Owner::Data { params },
            _ => Owner::Class {
                key: maker_of(&symbol),
                params,
            },
        });
        if !self.collecting {
            if let Some(alias) = template_self_alias(node)
                && let Some(class) = self.decls.classes.get(&symbol)
            {
                let this = Local::Value(class.own_type(&symbol));
                self.frames
                    .push(Frame::Locals(BTreeMap::from([(alias, this)])));
            }
            self.parent_arguments(node);
        }
        // The methods of an `enum` can name its cases alone.
        let outer = (kind == ClassKind::Enum && !self.collecting).then(|| {
            let module = self.ctx.module_path.child(&own_name);
            self.ctx.enter_module(module, false)
        });
        for stat in template_stats(node) {
            self.statement(stat, Some(&symbol));
        }
        if let Some(outer) = outer {
            self.ctx.leave_module(outer);
        }
        self.owners.pop();
        self.frames.truncate(depth);
        self.ctx.imports.truncate(imports);
        self.ctx.current_type_params = saved;
    }

    /// The cases of an `enum`, whose constructors are functions.
    fn enum_constructors(&mut self, node: &CstNode, params: &[String], own: &Ty) -> Vec<Case> {
        let mut symbols = enum_cases(&self.ctx.module_path, node)
            .map_or_else(Vec::new, |(_, cases)| cases)
            .into_iter();
        let mut cases = Vec::new();
        for case in template_stats(node)
            .into_iter()
            .filter_map(|s| s.child_rule("EnumCase"))
        {
            let constr = case.child_rule("ClassConstr");
            let lists = self.class_params(constr);
            let parent = case
                .child_rule("ConstrApps")
                .and_then(|c| c.child_rule("ConstrApp"))
                .and_then(|c| c.child_rule("SimpleType1"))
                .map(|t| self.parse(t));
            let mut ctor = constructor(params, &lists, parent.unwrap_or_else(|| own.clone()));
            ctor.has_default = constr.is_some_and(has_default);
            if lists.is_empty() {
                ctor.lists.clear();
            }
            // `case A, B` declares a case for each name.
            let names = if constr.is_some() {
                1
            } else {
                case.child_rules("Id").len()
            };
            for (symbol, name, _) in symbols.by_ref().take(names) {
                self.decls.defs.insert(symbol.clone(), ctor.clone());
                cases.push(Case {
                    name,
                    tag: ctor_hash(&symbol),
                    symbol,
                    fields: lists.concat(),
                });
            }
        }
        cases
    }

    fn parent_arguments(&mut self, node: &CstNode) {
        for (app, _) in parent_constr_apps(node) {
            let lists = app.child_rules("ParArgumentExprs");
            let Some(ty) = app.child_rule("SimpleType1").map(|ty| self.parse(ty)) else {
                continue;
            };
            if !lists.is_empty() {
                self.construct(&ty, &lists, None);
            } else if let Some(name) = ty.head_con()
                && self
                    .decls
                    .classes
                    .get(name)
                    .is_some_and(|c| c.ctor.has_default)
            {
                self.unsupported(app);
            }
        }
    }

    fn object(&mut self, node: &CstNode, case_object: bool) {
        let Some(name) = node.child_rule("Id").map(node_id_text) else {
            return;
        };
        let own = object_type(&qualified_symbol(&self.ctx.module_path, &name));
        let path = self.ctx.module_path.child(&name);
        if self.collecting && !self.naming {
            let mut class = Class::new(ClassKind::Object, Vec::new(), self.parents(node));
            class.module = Some(path.clone());
            class.case_object = case_object;
            self.decls.classes.insert(own.clone(), class);
        }
        let outer = self.ctx.enter_module(path, false);
        let imports = self.ctx.imports.len();
        self.frames.push(Frame::Class(self.own_type(&own)));
        if !self.collecting {
            self.parent_arguments(node);
        }
        for stat in template_stats(node) {
            self.statement(stat, None);
        }
        self.frames.pop();
        self.ctx.imports.truncate(imports);
        self.ctx.leave_module(outer);
    }

    /// The methods of the `implicit class` `node` are also those of its parameter.
    fn implicit_class(&mut self, node: &CstNode) {
        let symbol = class_ctor(&self.ctx.module_path, node).map(|(symbol, ..)| symbol);
        let Some(class) = symbol.and_then(|s| self.decls.classes.get(&s)) else {
            return;
        };
        let Some([receiver]) = class.ctor.lists.first().map(Vec::as_slice) else {
            return;
        };
        let methods = class.members.iter().filter_map(|(name, sig)| {
            let mut sig = sig.clone()?;
            sig.tparams.splice(0..0, class.params.iter().cloned());
            Some(Extension {
                name: name.clone(),
                receiver: receiver.clone(),
                sig,
            })
        });
        let methods: Vec<Extension> = methods.collect();
        self.decls.extensions.extend(methods);
    }

    /// The methods of an `extension`. Their type parameters are those of the clause too.
    fn extension(&mut self, node: &CstNode) {
        let saved = self.ctx.current_type_params.clone();
        let tparams = node
            .child_rule("DefTypeParamClause")
            .map_or_else(Vec::new, |c| extract_type_params_and_bounds(c).0);
        self.ctx.current_type_params.extend(tparams.iter().cloned());
        let receiver = node
            .child_rule("DefTermParam")
            .and_then(|p| p.child_rule("Param"))
            .map(|p| self.param(p));
        if let Some((param, ty)) = receiver {
            let this = Local::Value(ty.clone());
            self.frames
                .push(Frame::Locals(BTreeMap::from([(param, this)])));
            for dd in extension_methods_of(node) {
                let Some(name) = dd.child_rule("Id").map(node_id_text) else {
                    continue;
                };
                let inner = self.ctx.push_def_type_params(dd);
                let key = self.ctx.next_extension_symbol(&name);
                let mut def = self.head(dd, key);
                def.sig.tparams.splice(0..0, tparams.iter().cloned());
                if self.collecting {
                    if def.sig.has_by_name() {
                        self.decls.by_name.insert(name.clone());
                    }
                    self.decls.extensions.push(Extension {
                        name,
                        receiver: ty.clone(),
                        sig: def.sig,
                    });
                } else {
                    self.def_with(def, None);
                }
                self.ctx.current_type_params = inner;
            }
            self.frames.pop();
        }
        self.ctx.current_type_params = saved;
    }

    /// The bodies of a `given`.
    fn given(&mut self, node: &CstNode) {
        let index = self.ctx.next_given_index();
        let info = extract_given_info(&self.ctx.module_path, node, index);
        let Some(body) = node
            .child_rule("GivenTail")
            .and_then(|t| t.child_rule("GivenSig"))
            .and_then(|s| s.child_rule("GivenImpl"))
        else {
            return;
        };
        let saved = self.ctx.current_type_params.clone();
        self.ctx
            .current_type_params
            .extend(info.type_params.iter().cloned());
        self.owners.push(Owner::Def {
            key: qualified_symbol(&self.ctx.module_path, &info.name),
            params: info.type_params,
            overridden: None,
        });
        let ty = body
            .child_rule("GivenType")
            .or_else(|| {
                body.child_rule("ConstrApps")
                    .and_then(|c| c.child_rule("ConstrApp"))
                    .and_then(|c| c.child_rule("SimpleType1"))
            })
            .map_or(Ty::Undetermined, |t| self.parse(t));
        // The `using` parameters of the `given`.
        let tail = node.child_rule("GivenTail");
        let signature = tail.and_then(|t| t.child_rule("GivenSig"));
        let conditions = signature.map_or_else(Vec::new, |s| s.child_rules("GivenConditional"));
        let clauses = node.child_rule("GivenHead").into_iter().chain(conditions);
        let params = clauses.flat_map(|c| c.find_all("DefTermParam"));
        let locals = params
            .filter_map(|p| p.child_rule("Param"))
            .map(|p| self.param(p))
            .map(|(name, ty)| (name, Local::Value(ty)));
        let locals = Frame::Locals(locals.collect());
        self.frames.push(locals);
        if let Some(value) = body.child_rule("Body") {
            self.body(value, Some(&ty));
        } else {
            let body = body.child_rule("WithTemplateBody").unwrap_or(body);
            self.record(parameters_of(node), &ty);
            self.need_instance(&ty);
            self.instance_body(&ty, body);
        }
        self.frames.pop();
        self.owners.pop();
        self.ctx.current_type_params = saved;
    }

    /// The body of an anonymous class that extends `parent`.
    pub(super) fn instance_body(&mut self, parent: &Ty, container: &CstNode) {
        let stats = template_stats_from_body_container(container);
        self.frames.push(Frame::Class(parent.clone()));
        let members = (ANONYMOUS.to_owned(), Local::Value(parent.clone()));
        self.frames.push(Frame::Locals(BTreeMap::from([members])));
        // A method can use a value that comes after it.
        for pd in stats
            .iter()
            .filter_map(|s| s.child_rule("Def")?.child_rule("PatDef"))
        {
            let ty = pd
                .child_rule("Type")
                .map_or(Ty::Undetermined, |t| self.parse(t));
            for name in patdef_bound_names(pd) {
                self.bind(name, Local::Value(ty.clone()));
            }
        }
        self.declare_local_defs(&stats);
        for def in stats.iter().filter_map(|s| s.child_rule("Def")) {
            if let Some(pd) = def.child_rule("PatDef") {
                for (name, ty) in self.value_definition(pd) {
                    self.bind(name, Local::Value(ty));
                }
            } else if let Some(dd) = def.child_rule("DefDef") {
                let name = dd.child_rule("Id").map(node_id_text);
                let overridden =
                    (parent.head_con().zip(name)).map(|(c, name)| format!("{c}#{name}"));
                self.def_body(dd, self.local_key(dd), true, overridden);
            }
        }
        self.frames.pop();
        self.frames.pop();
    }

    /// The type that `node` writes, with the symbols of the classes.
    pub(super) fn parse(&self, node: &CstNode) -> Ty {
        self.canonical(&parse_scala_type(node, &self.ctx.current_type_params))
    }

    /// Infer `val pattern: Type = body` and give the names with their types.
    pub(super) fn value_definition(&mut self, pd: &CstNode) -> Vec<(String, Ty)> {
        self.value_definition_as(pd, None)
    }

    /// [`Self::value_definition`] where the value overrides one of the type `inherited`.
    fn value_definition_as(&mut self, pd: &CstNode, inherited: Option<&Ty>) -> Vec<(String, Ty)> {
        let written = pd.child_rule("Type").map(|t| self.parse(t));
        let found = pd
            .child_rule("Body")
            .map(|b| self.body(b, written.as_ref().or(inherited)));
        let ty = written.or(found).unwrap_or(Ty::Undetermined);
        if let Some(pattern) = pd.child_rule("Pattern2") {
            let mut vars = Vec::new();
            self.pattern2(pattern, &ty, &mut vars);
            return vars;
        }
        patdef_bound_names(pd)
            .into_iter()
            .map(|name| (name, ty.clone()))
            .collect()
    }
}

/// Whether a parameter in the lists of `node` has a default argument.
fn has_default(node: &CstNode) -> bool {
    let mut params = node.find_all("Param").into_iter();
    params.any(|p| p.child_rule("Expr").is_some())
}

fn extract_class_params(constr: Option<&CstNode>) -> Vec<String> {
    constr
        .and_then(|c| c.child_rule("ClsTypeParamClause"))
        .map_or_else(Vec::new, |c| extract_type_params_and_bounds(c).0)
}

fn constructor(params: &[String], lists: &[Vec<(String, Ty)>], ret: Ty) -> Sig {
    let mut lists: Vec<Vec<Ty>> = lists
        .iter()
        .map(|list| list.iter().map(|(_, t)| t.clone()).collect())
        .collect();
    if lists.is_empty() {
        lists.push(Vec::new());
    }
    Sig {
        tparams: params.to_vec(),
        lists,
        has_default: false,
        ret: Some(ret),
        ..Sig::default()
    }
}
