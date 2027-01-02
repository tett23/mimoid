//! The types that the declarations of a file give (ADR 0303).

use super::patterns::split_path;
use super::syntax::constant;
use super::{EXN, Expected, INT, Infer, Kind, TypeDef, UNIT, names_of, tuple};
use crate::lower::{
    ActiveKind, ParsedMemberHead, binding_active_pattern, binding_head, collect_type_member_defns,
    declared_key, declares_interface, exception_name, extract_member_param_specs,
    extract_primary_ctor_param_specs, find_first_token_kind, getter_of, is_rec_module,
    module_abbrev, nested_module, only_child_rule, parse_member_binding_head, plain_name,
    setter_of, type_parameter_names, type_parameters,
};
use mimoid_lang_common::infer::{
    DataCase, DataType, Display, RuntimeKind, RuntimeType, Scheme, free_metas,
};
use mimoid_lang_common::names::ModulePath;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// A `type` declaration while its group is inferred.
struct Declared<'a> {
    node: &'a CstNode,
    /// The path of the type, when its definition is in this file.
    path: Option<String>,
    name: String,
    /// The type of `this`.
    this: Ty,
    params: Vec<String>,
    /// The types that the names of the type parameters stand for.
    type_vars: BTreeMap<String, Ty>,
    /// The type of the parameters of the primary constructor.
    ctor: Ty,
    members: Vec<Member<'a>>,
}

struct Member<'a> {
    core: &'a CstNode,
    name: String,
    is_static: bool,
    ty: Ty,
    /// The types of the type parameters that the head writes.
    written: Vec<Ty>,
    type_vars: BTreeMap<String, Ty>,
}

fn allows_null(n: &CstNode) -> bool {
    n.child_rule("Attributes")
        .is_some_and(|a| a.collect_text().contains("AllowNullLiteral"))
}

/// Whether `n` has `private` or `internal`.
pub(super) fn is_private(n: &CstNode) -> bool {
    n.child_rule("Access")
        .is_some_and(|a| a.collect_text().trim() != "public")
}

/// Whether an attribute of `n` changes the text of the values of a type.
fn has_own_layout(n: &CstNode) -> bool {
    n.child_rule("Attributes").is_some_and(|a| {
        let text = a.collect_text();
        ["StructuredFormatDisplay", "CompilationRepresentation"]
            .iter()
            .any(|w| text.contains(w))
    })
}

/// The type of a union case with the fields `fields` of a value of the type `whole`.
fn case_type(fields: &[(String, Ty)], whole: &Ty) -> Ty {
    match fields {
        [] => whole.clone(),
        [(_, one)] => Ty::arrow(one.clone(), whole.clone()),
        _ => {
            let types = fields.iter().map(|(_, t)| t.clone()).collect();
            Ty::arrow(tuple(types), whole.clone())
        }
    }
}

impl Infer<'_> {
    /// Infer the declarations of the module or namespace `path`.
    pub(super) fn module(&mut self, path: ModulePath, decls: &[&CstNode], is_rec: bool) {
        let saved = self.names.enter_module(path, decls, is_rec);
        for d in decls {
            self.names.here = d.span.end.offset;
            if let Some(item) = d
                .child_rule("ModuleDeclCore")
                .and_then(|core| core.children.iter().find(|c| !c.is_token))
            {
                self.type_vars.clear();
                self.declaration(d, item);
            }
        }
        self.names.leave_module(saved);
    }

    fn declaration(&mut self, d: &CstNode, item: &CstNode) {
        self.allows_null = allows_null(d);
        self.display.has_own_layout = has_own_layout(d);
        match item.kind.as_str() {
            "OpenDecl" => {
                self.opens_generic_collections |=
                    item.collect_text().contains("System.Collections.Generic");
                // An unknown module is an error of the lowering.
                let _ = self.names.open_module(item);
            }
            "TypeDefns" => self.type_group(&item.find_all("TypeDefn")),
            "ModuleDefn" => {
                if let Some((name, inner, _)) = nested_module(d) {
                    let path = self.names.module_path.child(&name);
                    let outer = self.display.is_private;
                    let defined = item.child_rule("ModuleDefnAt");
                    self.display.is_private |= defined.is_some_and(is_private);
                    let is_rec = self.names.is_rec() || is_rec_module(d);
                    self.module(path, &inner, is_rec);
                    self.display.is_private = outer;
                } else if let Some((alias, target)) = module_abbrev(d)
                    && let Some(resolved) = self.names.resolve_module_ref(&target, false)
                {
                    self.names
                        .declare_module_abbrev(&alias, d.span.end.offset, resolved);
                }
            }
            "ExceptionDefn" => self.exception(item),
            "LetDecl" => {
                if let Some(la) = item.child_rule("LetAt") {
                    self.top_level_let(la);
                }
            }
            "SeqItem" => {
                self.expr(item, Expected::Nothing);
            }
            "ValSig" => {
                if let (Some(name), Some(t)) = (
                    item.child_rule("IdentOrOp"),
                    item.child_rule("TypeWithConstraints"),
                ) {
                    let ty = self.annotation(t);
                    let scheme = self.generalize(&ty, false);
                    let sym = self.names.top_sym(name.collect_text().trim());
                    self.file.values.insert(sym, scheme);
                }
            }
            _ => {}
        }
    }

    /// The name and the type of the constant that `b` defines with the attribute `Literal`. In a
    /// pattern the name stands for the value of the constant.
    fn literal_binding(&mut self, b: &CstNode) -> Option<(String, Ty)> {
        let head = b.child_rule("HeadPattern")?;
        let annotation = head
            .find_first("PatternTyped")
            .and_then(|p| p.child_rule("TypeWithConstraints"));
        let name = find_first_token_kind(head, "IdentText")?.text.clone();
        let is_variable = Self::pattern_variable(head).is_some() || annotation.is_some();
        if !is_variable || !self.names.defines_literal(&name) {
            return None;
        }
        let ty = match annotation {
            Some(a) => self.annotation(a),
            None => self.s.fresh(),
        };
        self.want(b.child_rule("Block")?, &ty);
        Some((name, ty))
    }

    /// Keep the types that a top-level definition shares with what follows it.
    fn define(&mut self, sym: String, scheme: Scheme) {
        self.share(&scheme.ty);
        self.file.values.insert(sym, scheme);
    }

    /// Keep what is not solved in the type of a definition from being generalized.
    fn share(&mut self, ty: &Ty) {
        let mut metas = Vec::new();
        free_metas(&self.s, ty, &mut metas);
        if !metas.is_empty() {
            self.shared.push(ty.clone());
        }
    }

    fn top_level_let(&mut self, la: &CstNode) {
        let bindings = la.child_rules("Binding");
        let recursive = la.has_token("rec") || bindings.len() > 1;
        // A value with type parameters is computed at each use like a function (ADR 0326).
        let is_function = |b: &CstNode| {
            binding_head(b).is_some_and(|h| !h.params.is_empty() || !h.type_params.is_empty())
        };
        let functions: Vec<(&CstNode, String, Ty)> = bindings
            .iter()
            .filter(|b| is_function(b))
            .filter_map(|&b| {
                let sym = self.names.top_sym(&Self::function_name(b)?);
                Some((b, sym, self.s.fresh()))
            })
            .collect();
        let outer = self.type_vars.clone();
        for (b, sym, t) in &functions {
            let Some(head) = binding_head(b).filter(|h| !h.type_params.is_empty()) else {
                continue;
            };
            let written = self.declare_type_params(b, &head.type_params, b.has_token("inline"));
            let params = head.params.iter().map(|p| self.annotated(p)).collect();
            let result = match annotated_result(b) {
                Some(a) => self.annotation(a),
                None => self.s.fresh(),
            };
            self.same(b, t, &Ty::arrows(params, result));
            self.file.written.insert(sym.clone(), written);
            self.type_vars.clone_from(&outer);
        }
        let shared = self.shared.len();
        if recursive {
            for (_, sym, t) in &functions {
                self.shared.push(t.clone());
                let vars = names_of(self.written(sym)).collect();
                let ty = t.clone();
                self.file.values.insert(sym.clone(), Scheme { vars, ty });
            }
        }
        for (b, sym, t) in &functions {
            let result = self.active_cases(sym);
            let names = binding_head(b).map(|h| h.type_params).unwrap_or_default();
            let written = self.written(sym).to_vec();
            self.type_vars
                .extend(names.into_iter().zip(written.iter().cloned()));
            let f = self.function(b);
            if !written.is_empty() {
                self.type_vars.clone_from(&outer);
            }
            if let Some((cases, params)) = result {
                let probable = Ty::arrows((0..params).map(|_| self.s.fresh()).collect(), cases);
                self.same(b, &f, &probable);
            }
            self.same(b, t, &f);
        }
        self.shared.truncate(shared);
        for (b, sym, t) in functions {
            let written = self.file.written.remove(&sym).unwrap_or_default();
            let is_inline = b.has_token("inline");
            let (scheme, written) = self.generalize_written(&t, &written, is_inline);
            if !written.is_empty() {
                self.file.written.insert(sym.clone(), written);
            }
            if is_inline
                && binding_head(b).is_some_and(|h| !h.params.is_empty())
                && binding_active_pattern(b).is_none()
                && b.child_rule("Block").is_some()
            {
                self.file.inline_fns.insert(sym.clone());
            }
            self.define(sym, scheme);
        }
        for b in bindings.into_iter().filter(|b| !is_function(b)) {
            if let Some((name, ty)) = self.literal_binding(b) {
                let sym = self.names.top_sym(&name);
                self.define(sym, Scheme::mono(ty));
                continue;
            }
            for (name, scheme) in self.value_binding(b) {
                let sym = self.names.top_sym(&name);
                self.define(sym, scheme);
            }
        }
    }

    /// The type of the cases of the complete active pattern that the function `sym` defines
    /// (ADR 0063), and the number of the parameters of the function. The cases become the
    /// constructors that the function returns.
    fn active_cases(&mut self, sym: &str) -> Option<(Ty, usize)> {
        let cases: Vec<(String, String, usize, usize)> = self
            .names
            .file_names
            .cases_of(sym)
            .into_iter()
            .filter_map(|(name, c)| {
                let ActiveKind::Choice { ctor, arity, .. } = &c.kind else {
                    return None;
                };
                Some((name.clone(), ctor.clone(), *arity, c.params))
            })
            .collect();
        let params = cases.first()?.3;
        let names: Vec<&str> = cases.iter().map(|(name, ..)| name.as_str()).collect();
        let parts: Vec<Ty> = cases.iter().map(|_| self.s.fresh()).collect();
        let head = Ty::con(&format!("active:{sym}|{}", names.join("|")));
        let ty = Ty::apps(head, parts.clone());
        for ((_, ctor, arity, _), part) in cases.into_iter().zip(parts) {
            let t = if arity == 0 {
                ty.clone()
            } else {
                Ty::arrow(part, ty.clone())
            };
            self.file.values.insert(ctor, Scheme::mono(t));
        }
        Some((ty, params))
    }

    // Types ---------------------------------------------------------------------------

    fn type_group(&mut self, defns: &[&CstNode]) {
        let mut group: Vec<Declared> = defns.iter().filter_map(|td| self.declare(td)).collect();
        // The other declarations of the group may use an abbreviation before its line.
        let is_abbreviation = |d: &&mut Declared| abbreviated(d.node).is_some();
        for d in group.iter_mut().filter(is_abbreviation) {
            self.representation(d);
        }
        for d in group.iter_mut().filter(|d| !is_abbreviation(d)) {
            self.representation(d);
        }
        for d in &mut group {
            self.signatures_of(d);
        }
        for d in &group {
            self.bodies_of(d);
        }
        for d in group {
            self.generalize_members(d);
        }
    }

    fn declare<'n>(&mut self, td: &'n CstNode) -> Option<Declared<'n>> {
        let head = td.child_rule("TypeName")?;
        let long = head
            .child_rule("LongIdentNoSp")
            .or_else(|| head.child_rule("LongIdent"))?
            .collect_text();
        let name = declared_key(head)?;
        let own = type_parameters(head);
        let extended = td
            .child_rule("TypeDefnRhs")
            .is_some_and(|r| r.child_rule("TypeBodyAt").is_none() && r.has_token("with"));
        let path = if extended {
            let mut path = split_path(long.split('<').next().unwrap_or(&long));
            path.pop();
            path.push(name.clone());
            self.find_type(&path).or_else(|| {
                let raw = long.split('<').next().unwrap_or(&long).trim();
                let short = raw.rsplit('.').next().unwrap_or(raw);
                super::patterns::known_type(short)
                    .filter(|(_, arity)| *arity == own.len())
                    .map(|(con, _)| con.to_owned())
            })
        } else {
            Some(self.names.module_path.child(&name).dotted())
        };
        let params = match path.as_deref().and_then(|p| self.type_def(p)) {
            Some(d) if extended => d.params.clone(),
            _ => own.clone(),
        };
        let vars: Vec<Ty> = params.iter().map(|p| Ty::var(p)).collect();
        let type_vars = own.into_iter().zip(vars.iter().cloned()).collect();
        let this = match &path {
            Some(p) => Ty::apps(Ty::con(p), vars),
            None => Ty::Undetermined,
        };
        if let (Some(p), false) = (&path, extended) {
            self.file.types.insert(
                p.clone(),
                TypeDef {
                    params: params.clone(),
                    is_interface: declares_interface(td),
                    allows_null: self.allows_null || allows_null(td),
                    ..TypeDef::default()
                },
            );
            let kind = RuntimeKind::Class {
                allows_null: self.allows_null || allows_null(td),
            };
            let name = self.names.runtime_name(&name);
            let ty = RuntimeType { name, kind };
            self.file.runtime_types.insert(p.clone(), ty);
        }
        Some(Declared {
            node: td,
            path,
            name,
            this,
            params,
            type_vars,
            ctor: Ty::con(UNIT),
            members: Vec::new(),
        })
    }

    /// The definition of the type of `d` in this file, to change it.
    fn definition(&mut self, d: &Declared) -> Option<&mut TypeDef> {
        let path = d.path.as_deref()?;
        if !self.file.types.contains_key(path) {
            // `type T with` adds to a type of another file (or a built-in .NET type).
            let def = match self.known.type_def(path) {
                Some(known) => known.clone(),
                None => TypeDef {
                    params: d.params.clone(),
                    kind: Kind::Class,
                    ..TypeDef::default()
                },
            };
            self.file.types.insert(path.to_owned(), def);
        }
        self.file.types.get_mut(path)
    }

    fn representation(&mut self, d: &Declared) {
        let td = d.node;
        self.type_vars = d.type_vars.clone();
        if let Some(t) = abbreviated(td) {
            let ty = self.annotation(t);
            if let Some(def) = self.definition(d) {
                def.kind = Kind::Abbreviation(ty);
            }
            return;
        }
        let Some(tr) = td
            .child_rule("TypeDefnRhs")
            .and_then(|r| r.child_rule("TypeBodyAt"))
            .and_then(|b| b.child_rule("TypeRepr"))
        else {
            return;
        };
        let mut cases = tr.find_all("UnionCase");
        if cases.is_empty()
            && (tr.child_rule("UnionFields").is_some() || tr.child_rule("SConst").is_some())
        {
            cases.push(tr);
        }
        if cases.iter().any(|c| c.child_rule("SConst").is_some()) {
            let is_int = cases.iter().all(|c| {
                let value = c.child_rule("SConst").map(CstNode::collect_text);
                value.is_some_and(|v| constant(&v) == Ty::con(INT))
            });
            self.runtime_kind(d, RuntimeKind::Enum { is_int });
            self.structure(d, Vec::new(), Kind::Enum);
        } else if !cases.is_empty() {
            // The class of a value of another union is that of its case.
            let is_shown =
                cases.len() == 1 || cases.iter().all(|c| c.child_rule("UnionFields").is_none());
            self.runtime_kind(d, RuntimeKind::Union { is_shown });
            let cases = cases
                .into_iter()
                .filter_map(|c| self.union_case(d, c))
                .collect();
            self.structure(d, cases, Kind::Union);
        } else if let Some(fields) = tr
            .child_rule("RecordRepr")
            .and_then(|r| r.child_rule("RecordFieldsAt"))
        {
            let fields: Vec<(String, Ty)> = fields
                .child_rules("RecordField")
                .into_iter()
                .filter_map(|f| {
                    let name = find_first_token_kind(f, "IdentText")?.text.clone();
                    let ty = self.annotation(f.child_rule("Type")?);
                    Some((name, ty))
                })
                .collect();
            let record = self.names.records.iter().rev().find(|r| r.name == d.name);
            let case = record.map(|r| DataCase {
                name: plain_name(&r.name).to_owned(),
                symbol: r.ctor.clone(),
                tag: r.tag,
                fields: fields.clone(),
            });
            self.runtime_kind(d, RuntimeKind::Record);
            self.structure(d, case.into_iter().collect(), Kind::Record(fields));
        }
    }

    fn runtime_kind(&mut self, d: &Declared, kind: RuntimeKind) {
        let path = d.path.as_ref();
        if let Some(ty) = path.and_then(|p| self.file.runtime_types.get_mut(p)) {
            ty.kind = kind;
        }
    }

    /// Record how the values of the type of `d` are built.
    fn structure(&mut self, d: &Declared, cases: Vec<DataCase>, kind: Kind) {
        let members = collect_type_member_defns(d.node);
        let defines = |method: &str| {
            members.iter().any(|m| {
                m.find_first("MemberBinding").is_some_and(|b| {
                    let text = b.collect_text();
                    text.split('=').next().is_some_and(|h| h.contains(method))
                })
            })
        };
        let compares_itself = d.node.child_rule("Attributes").is_some_and(|a| {
            let text = a.collect_text();
            [
                "CustomEquality",
                "ReferenceEquality",
                "NoEquality",
                "CustomComparison",
                "NoComparison",
            ]
            .iter()
            .any(|w| text.contains(w))
        }) || defines(".Equals");
        let body = d
            .node
            .child_rule("TypeDefnRhs")
            .and_then(|r| r.child_rule("TypeBodyAt"));
        let display = Display {
            is_record: matches!(kind, Kind::Record(_)),
            is_private: self.display.is_private
                || is_private(d.node)
                || body.is_some_and(is_private),
            has_own_text: defines(".ToString"),
            has_own_layout: self.display.has_own_layout || has_own_layout(d.node),
        };
        if let Some(path) = d.path.clone()
            && !compares_itself
        {
            let params = d.params.clone();
            let data = DataType {
                params,
                cases,
                display,
            };
            self.file.data.insert(path, data);
        }
        if let Some(def) = self.definition(d) {
            def.kind = kind;
        }
    }

    /// `exception E of ...`: the message shows the fields like the case `E` of a union.
    fn exception(&mut self, ed: &CstNode) {
        let Some(name) = find_first_token_kind(ed, "IdentText").map(|t| t.text.clone()) else {
            return;
        };
        let Some((symbol, tag, _)) = self.names.known_ctors.get(&name).cloned() else {
            return;
        };
        let fields = self.case_fields(ed);
        let ty = case_type(&fields, &Ty::con(EXN));
        let vars = Vec::new();
        self.file.values.insert(symbol.clone(), Scheme { vars, ty });
        let path = self.names.module_path.child(&exception_name(&name));
        let exc_type = path.dotted();
        if let Some(members) = ed.child_rule("MembersAt") {
            let mut def = TypeDef {
                bases: vec![Ty::con(EXN)],
                ..TypeDef::default()
            };
            for (i, (_, fty)) in fields.iter().enumerate() {
                def.members
                    .insert(format!("Data{i}"), Scheme::mono(fty.clone()));
            }
            let mut checked = Vec::new();
            for md in members.child_rules("MemberDefn") {
                let Some(core) = md.child_rule("MemberCore") else {
                    continue;
                };
                if let Some((mname, mty)) = self.signature(core) {
                    def.members.insert(mname.clone(), Scheme::mono(mty.clone()));
                    checked.push((core, mname, mty));
                }
            }
            self.file.types.insert(exc_type.clone(), def);
            let this = Ty::con(&exc_type);
            for (core, _, mty) in &checked {
                self.type_vars.clear();
                if let Some(p) = core.child_rule("AutoProperty") {
                    let t = self.body(p.child_rule("Block"), None);
                    self.same(p, mty, &t);
                } else if let Some(b) = core.child_rule("MemberBinding") {
                    self.member_body(b, core.has_token("static"), &this, mty);
                }
            }
            let generalized: Vec<(String, Scheme)> = checked
                .into_iter()
                .map(|(_, mname, mty)| (mname, self.generalize(&mty, false)))
                .collect();
            if let Some(def) = self.file.types.get_mut(&exc_type) {
                for (mname, scheme) in generalized {
                    def.members.insert(mname, scheme);
                }
            }
        }
        let case = DataCase {
            name,
            symbol,
            tag,
            fields,
        };
        let data = DataType {
            params: Vec::new(),
            cases: vec![case],
            display: Display::default(),
        };
        self.file.data.insert(exc_type, data);
    }

    /// The names and the types of the fields of the union case `c`.
    fn case_fields(&mut self, c: &CstNode) -> Vec<(String, Ty)> {
        c.child_rule("UnionFields")
            .map(|f| f.child_rules("UnionField"))
            .unwrap_or_default()
            .into_iter()
            .map(|f| {
                let name = f
                    .child_rule("IdentTok")
                    .map(|n| n.collect_text().trim().to_owned())
                    .unwrap_or_default();
                let ty = f
                    .child_rule("AppType")
                    .map_or(Ty::Undetermined, |t| self.annotation(t));
                (name, ty)
            })
            .collect()
    }

    fn union_case(&mut self, d: &Declared, c: &CstNode) -> Option<DataCase> {
        let name = find_first_token_kind(c, "IdentText")?.text.clone();
        let (symbol, tag, _) = self
            .names
            .known_ctors
            .get(&format!("{}.{name}", d.name))
            .cloned()?;
        let fields = self.case_fields(c);
        let ty = match c.child_rule("Type") {
            Some(_) => Ty::Undetermined,
            None => case_type(&fields, &d.this),
        };
        let vars = d.params.clone();
        self.file.values.insert(symbol.clone(), Scheme { vars, ty });
        Some(DataCase {
            name,
            symbol,
            tag,
            fields,
        })
    }

    /// The types that the heads of the members and the primary constructor give.
    fn signatures_of(&mut self, d: &mut Declared) {
        let mut overloaded = BTreeSet::new();
        let cores: Vec<&CstNode> = collect_type_member_defns(d.node)
            .into_iter()
            .filter_map(|m| m.child_rule("MemberCore"))
            .collect();
        for core in &cores {
            self.type_vars = d.type_vars.clone();
            if let Some(i) = core.child_rule("InheritClause") {
                if let Some(t) = i.child_rule("Type") {
                    let base = self.annotation(t);
                    if let Some(def) = self.definition(d)
                        && !def.bases.contains(&base)
                    {
                        def.bases.push(base);
                    }
                }
                continue;
            }
            let names = member_type_params(core);
            let written = self.declare_type_params(core, &names, core.has_token("inline"));
            let Some((name, ty)) = self.signature(core) else {
                continue;
            };
            if d.members.iter().any(|m| m.name == name) {
                overloaded.insert(name.clone());
            }
            d.members.push(Member {
                core,
                name,
                is_static: core.has_token("static"),
                ty,
                written,
                type_vars: std::mem::take(&mut self.type_vars),
            });
        }
        for (name, is_static, scheme, written, specs) in d
            .members
            .iter()
            .map(|m| {
                let vars = d.params.iter().cloned().chain(names_of(&m.written));
                let vars = vars.collect();
                let written = m.written.clone();
                let specs = m
                    .core
                    .child_rule("MemberBinding")
                    .and_then(|mb| parse_member_binding_head(mb, m.is_static))
                    .and_then(|head| extract_member_param_specs(&head.param_aps));
                (
                    m.name.clone(),
                    m.is_static,
                    Scheme {
                        vars,
                        ty: m.ty.clone(),
                    },
                    written,
                    specs,
                )
            })
            .collect::<Vec<_>>()
        {
            if overloaded.contains(&name) {
                if let Some(def) = self.definition(d) {
                    def.overloads.entry(name.clone()).or_default().push(scheme);
                    def.overload_written
                        .entry(name.clone())
                        .or_default()
                        .push(written);
                    def.members
                        .entry(name)
                        .or_insert_with(|| Scheme::mono(Ty::Undetermined));
                }
                continue;
            }
            if is_static {
                let sym = self.names.top_sym(&format!("{}.{name}", d.name));
                if !written.is_empty() {
                    self.file.written.insert(sym.clone(), written.clone());
                }
                if let Some(specs) = &specs
                    && !specs.is_empty()
                {
                    self.file.param_specs.insert(sym.clone(), specs.clone());
                }
                self.file.values.insert(sym, scheme.clone());
            }
            if let Some(def) = self.definition(d) {
                if !written.is_empty() {
                    def.written.insert(name.clone(), written);
                }
                if let Some(specs) = specs
                    && !specs.is_empty()
                {
                    def.member_param_specs.insert(name.clone(), specs);
                }
                def.members.insert(name, scheme);
            }
        }
        // Other constructors take other arguments.
        let others = cores.iter().any(|c| c.child_rule("CtorBody").is_some());
        let primary = d.node.child_rule("PrimaryCtor");
        if primary.is_none() && !others {
            return;
        }
        let ctor_specs = primary.and_then(extract_primary_ctor_param_specs);
        if let Some(p) = primary.and_then(|pc| pc.child_rule("Pattern")) {
            d.ctor = if ctor_specs
                .as_ref()
                .is_some_and(|s| s.iter().any(|p| p.optional))
            {
                self.annotated(p)
            } else {
                self.s.fresh()
            };
        }
        let arg = if others {
            Ty::Undetermined
        } else {
            d.ctor.clone()
        };
        let sym = self.names.top_sym(&d.name);
        if let Some(specs) = ctor_specs
            && !specs.is_empty()
        {
            self.file.param_specs.insert(sym.clone(), specs);
        }
        let scheme = Scheme {
            vars: d.params.clone(),
            ty: Ty::arrow(arg, d.this.clone()),
        };
        self.file.values.insert(sym, scheme);
    }

    /// The type that the annotations of the parameter `p` give.
    fn annotated(&mut self, p: &CstNode) -> Ty {
        let tuple_of = ["Pattern", "PatternOr", "PatternAnd", "PatternTuple"]
            .iter()
            .try_fold(p, |n, kind| only_child_rule(n, kind));
        let items = tuple_of.map(|n| n.child_rules("PatternTyped"));
        let types = items.unwrap_or_default().into_iter().map(|item| {
            match item.child_rule("TypeWithConstraints") {
                Some(a) => self.annotation(a),
                None => self.s.fresh(),
            }
        });
        match <[Ty; 1]>::try_from(types.collect::<Vec<_>>()) {
            Ok([one]) => one,
            Err(none) if none.is_empty() => self.s.fresh(),
            Err(many) => tuple(many),
        }
    }

    /// The name of a member and the type that its head gives.
    fn signature(&mut self, core: &CstNode) -> Option<(String, Ty)> {
        if let Some(p) = core.child_rule("AutoProperty") {
            let name = find_first_token_kind(p, "IdentText")?.text.clone();
            let ty = match p.child_rule("Type") {
                Some(t) => self.annotation(t),
                None => self.s.fresh(),
            };
            return Some((name, ty));
        }
        if let Some(a) = core.child_rule("AbstractSig") {
            let name = a.child_rule("IdentOrOp")?.collect_text().trim().to_owned();
            return Some((name, self.annotation(a.child_rule("TypeWithConstraints")?)));
        }
        if let Some(b) = core.child_rule("MemberBinding") {
            let head = parse_member_binding_head(b, core.has_token("static"))?;
            let is_generic = !head.type_params.is_empty();
            let has_opt = extract_member_param_specs(&head.param_aps)
                .is_some_and(|specs| specs.iter().any(|s| s.optional));
            let params = head.param_aps.iter().map(|p| {
                if is_generic || has_opt {
                    self.annotated(p)
                } else {
                    self.s.fresh()
                }
            });
            let params = params.collect();
            let result = match annotated_result(b) {
                Some(t) => self.annotation(t),
                None => self.s.fresh(),
            };
            return Some((member_name(&head), Ty::arrows(params, result)));
        }
        // `val x: T`
        let name = core
            .child_rule("IdentTok")?
            .collect_text()
            .trim()
            .to_owned();
        Some((name, self.annotation(core.child_rule("Type")?)))
    }

    fn bodies_of(&mut self, d: &Declared) {
        let mark = self.locals.len();
        self.type_vars = d.type_vars.clone();
        if let Some(p) = d
            .node
            .child_rule("PrimaryCtor")
            .and_then(|c| c.child_rule("Pattern"))
        {
            self.pattern(p, &d.ctor);
        }
        if let Some(this) = d.node.child_rule("IdentTok") {
            let this = this.collect_text().trim().to_owned();
            self.locals.push((this, Scheme::mono(d.this.clone())));
        }
        let cores: Vec<&CstNode> = collect_type_member_defns(d.node)
            .into_iter()
            .filter_map(|m| m.child_rule("MemberCore"))
            .collect();
        for core in &cores {
            if let Some(la) = core.child_rule("LetAt") {
                self.let_at(la);
            } else if let Some(b) = core.child_rule("BlockAt") {
                self.expr(b, Expected::Nothing);
            } else if let Some(arg) = core
                .child_rule("InheritClause")
                .and_then(|i| i.child_rule("Atomic"))
            {
                self.expr(arg, Expected::Nothing);
            }
        }
        for core in &cores {
            if core.has_token("interface")
                && let Some(t) = core.child_rule("Type")
                && let Some(members) = core.child_rule("MembersAt")
            {
                self.type_vars = d.type_vars.clone();
                let interface = self.annotation(t);
                self.implementations(members, &interface, &d.this);
            }
        }
        for m in &d.members {
            self.type_vars = m.type_vars.clone();
            if let Some(p) = m.core.child_rule("AutoProperty") {
                let t = self.body(p.child_rule("Block"), None);
                self.same(p, &m.ty, &t);
            } else if let Some(b) = m.core.child_rule("MemberBinding") {
                self.member_body(b, m.is_static, &d.this, &m.ty);
            }
        }
        self.locals.truncate(mark);
    }

    /// Check the body of a member against its type.
    fn member_body(&mut self, b: &CstNode, is_static: bool, this: &Ty, ty: &Ty) {
        let Some(head) = parse_member_binding_head(b, is_static) else {
            return;
        };
        let mark = self.locals.len();
        if let Some(name) = &head.self_name {
            self.locals.push((name.clone(), Scheme::mono(this.clone())));
        }
        let mut rest = self.s.shallow(ty);
        for p in &head.param_aps {
            let (dom, cod) = match rest {
                Ty::Pi { dom, cod, .. } => (*dom, self.s.shallow(&cod)),
                _ => (Ty::Undetermined, Ty::Undetermined),
            };
            self.pattern(p, &dom);
            rest = cod;
        }
        if let Some(body) = b.child_rule("Block") {
            self.result_body(body, &rest);
        } else if let Some(get) = getter_of(b) {
            self.result_body(get.block, &rest);
        }
        self.locals.truncate(mark);
        // `set i v = ...`, where the head has the types of the indexes and of the value
        let Some(set) = setter_of(b) else {
            return;
        };
        if let Some(name) = &head.self_name {
            self.locals.push((name.clone(), Scheme::mono(this.clone())));
        }
        let (value, indexes) = match set.params.split_last() {
            Some((value, indexes)) => (Some(value), indexes),
            None => (None, &[][..]),
        };
        let mut rest = self.s.shallow(ty);
        for p in indexes {
            let (dom, cod) = match rest {
                Ty::Pi { dom, cod, .. } => (*dom, self.s.shallow(&cod)),
                _ => (Ty::Undetermined, Ty::Undetermined),
            };
            self.pattern(p, &dom);
            rest = cod;
        }
        if let Some(value) = value {
            self.pattern(value, &rest);
        }
        self.expr(set.block, Expected::Nothing);
        self.locals.truncate(mark);
    }

    /// Check the body of a function whose result is `ty`.
    fn result_body(&mut self, body: &CstNode, ty: &Ty) {
        match self.s.shallow(ty) {
            Ty::Meta(m) => {
                let t = self.expr(body, Expected::Nothing);
                self.same(body, &Ty::Meta(m), &t);
            }
            t => {
                self.expr(body, Expected::Want(&t));
            }
        }
    }

    /// Check the members of an implementation of `interface` in a value of the type `this`.
    pub(super) fn implementations(&mut self, members: &CstNode, interface: &Ty, this: &Ty) {
        for core in members
            .child_rules("MemberDefn")
            .into_iter()
            .filter_map(|m| m.child_rule("MemberCore"))
        {
            let Some(b) = core.child_rule("MemberBinding") else {
                continue;
            };
            let interface = self.s.shallow(interface);
            let ty = parse_member_binding_head(b, false)
                .and_then(|h| self.member_type(&interface, &member_name(&h)))
                .unwrap_or(Ty::Undetermined);
            self.member_body(b, false, this, &ty);
        }
    }

    fn generalize_members(&mut self, d: Declared) {
        let mut overload_idx: BTreeMap<String, usize> = BTreeMap::new();
        for m in &d.members {
            let inline = m.core.has_token("inline");
            let (generalized, written) = self.generalize_written(&m.ty, &m.written, inline);
            let Some(def) = self.definition(&d) else {
                return;
            };
            if def.overloads.contains_key(&m.name) {
                let idx = *overload_idx
                    .entry(m.name.clone())
                    .and_modify(|c| *c += 1)
                    .or_insert(0);
                if let Some(list) = def.overloads.get_mut(&m.name)
                    && let Some(slot) = list.get_mut(idx)
                {
                    slot.ty = generalized.ty.clone();
                    for var in generalized.vars {
                        if !slot.vars.contains(&var) {
                            slot.vars.push(var);
                        }
                    }
                    let ty = slot.ty.clone();
                    if !written.is_empty()
                        && let Some(wlist) = def.overload_written.get_mut(&m.name)
                        && let Some(wslot) = wlist.get_mut(idx)
                    {
                        *wslot = written;
                    }
                    self.share(&ty);
                }
                continue;
            }
            let Some(scheme) = def.members.get_mut(&m.name) else {
                continue;
            };
            if scheme.ty == Ty::Undetermined {
                continue;
            }
            scheme.ty = generalized.ty;
            for var in generalized.vars {
                if !scheme.vars.contains(&var) {
                    scheme.vars.push(var);
                }
            }
            let scheme = scheme.clone();
            if !written.is_empty() {
                def.written.insert(m.name.clone(), written.clone());
            }
            if m.is_static {
                let sym = self.names.top_sym(&format!("{}.{}", d.name, m.name));
                if !written.is_empty() {
                    self.file.written.insert(sym.clone(), written);
                }
                self.define(sym, scheme);
            } else {
                self.share(&scheme.ty);
            }
        }
        self.share(&d.ctor);
        // The bodies gave the types of the parameters, where each use has types of its own for the
        // type parameters of the class.
        let sym = self.names.top_sym(&d.name);
        if let Some(scheme) = self.file.values.get_mut(&sym) {
            scheme.ty = self.s.apply(&scheme.ty);
        }
    }
}

/// The names of the type parameters that the head of the member `core` writes.
fn member_type_params(core: &CstNode) -> Vec<String> {
    if let Some(list) = core
        .child_rule("AbstractSig")
        .and_then(|a| a.child_rule("TypeArgsAdj"))
    {
        return type_parameter_names(list);
    }
    core.child_rule("MemberBinding")
        .and_then(binding_head)
        .map(|h| h.type_params)
        .unwrap_or_default()
}

fn member_name(head: &ParsedMemberHead) -> String {
    head.mname.clone()
}

/// The annotation of the result of a member.
fn annotated_result(b: &CstNode) -> Option<&CstNode> {
    b.child_rule("HeadPattern")?
        .find_first("PatternTyped")?
        .child_rule("TypeWithConstraints")
}

/// The type that a declaration abbreviates.
fn abbreviated(td: &CstNode) -> Option<&CstNode> {
    let repr = td
        .child_rule("TypeDefnRhs")?
        .child_rule("TypeBodyAt")?
        .child_rule("TypeRepr")?;
    if repr.has_token("delegate") {
        return None;
    }
    repr.child_rule("Type")
}
