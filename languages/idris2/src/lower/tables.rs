//! The type tables of an Idris 2 program (ADR 0057): declared types of functions and
//! constructors, `record`s, `interface`s and implementations, read from the declarations of
//! this file and, through the name tables (ADR 0052), of the imported modules.

use super::{LowerCtx, clause_head_and_arity, clean_idr_name, split_qualified};
use mimoid_lang_common::names::{ExportedName, ModulePath, NameKind, qualified_symbol};
use mimoid_lang_common::peghs::{CstNode, unsupported_declaration};
use mimoid_lang_common::types::{Constraint, Instance, Interface, Literal, Quantity, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// A declared type: constraints (`C a =>` and `{auto _ : C a}` at the front) and the rest.
/// Free type variables and leading implicit binders are the implicit arguments.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FnType {
    pub ty: Ty,
    pub constraints: Vec<Constraint>,
}

impl FnType {
    pub fn plain(ty: Ty) -> Self {
        Self {
            ty,
            constraints: Vec::new(),
        }
    }
}

/// A `record`: a single-constructor data type with one projection per field.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RecordInfo {
    pub name: String,
    pub params: Vec<String>,
    pub param_implicits: Vec<bool>,
    pub ctor_sym: String,
    pub tag: u32,
    pub fields: Vec<(String, Ty)>,
    pub proj_syms: Vec<String>,
}

impl RecordInfo {
    pub fn ty(&self) -> Ty {
        Ty::apps(
            Ty::Con(self.name.clone()),
            self.params.iter().map(|p| Ty::var(p)).collect(),
        )
    }

    pub fn field_index(&self, f: &str) -> Option<usize> {
        self.fields.iter().position(|(n, _)| n == f)
    }
}

/// An `interface` and the constructor of its dictionaries. `defaults[i]` is the symbol of
/// the default implementation of method `i`, which takes the dictionary first.
/// `determining` lists the positions of the determining parameters (`| a`, ADR 0062);
/// empty when the interface has none.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct IfaceInfo {
    pub iface: Interface,
    pub ctor_sym: String,
    pub tag: u32,
    pub defaults: Vec<Option<String>>,
    pub determining: Vec<usize>,
}

impl IfaceInfo {
    pub fn arity(&self) -> usize {
        self.iface.supers.len() + self.iface.methods.len()
    }
}

/// A `Type`-returning definition of one clause that a type can unfold once.
#[derive(Clone, Debug)]
pub(super) struct TypeDef {
    pub params: Vec<String>,
    pub body: Option<CstNode>,
    pub body_ty: Option<Ty>,
    pub ns: ModulePath,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Tables {
    /// Data and record types of this file: (namespace, name) -> qualified type name.
    pub types: BTreeMap<(ModulePath, String), String>,
    /// Interfaces of this file: (namespace, name) -> qualified interface name.
    pub iface_names: BTreeMap<(ModulePath, String), String>,
    /// Declared types of top-level functions, by symbol.
    pub fn_types: BTreeMap<String, FnType>,
    /// Types of constructors, by symbol.
    pub ctor_types: BTreeMap<String, FnType>,
    pub records: BTreeMap<String, RecordInfo>,
    /// Field name -> the records that have it.
    pub fields: BTreeMap<String, Vec<String>>,
    pub ifaces: BTreeMap<String, IfaceInfo>,
    /// Method name -> (interface, method index).
    pub methods: BTreeMap<String, Vec<(String, usize)>>,
    pub instances: Vec<Instance>,
    /// `Type`-returning definitions of this file, by (namespace, name).
    pub type_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Imported `Type`-returning definitions: (module, name) -> TypeDef.
    pub imported_type_defs: BTreeMap<(ModulePath, String), TypeDef>,
    /// Imported data and record types: (module, name) -> qualified type name.
    pub imported_types: BTreeMap<(ModulePath, String), String>,
    /// Imported interfaces: (module, name) -> qualified interface name.
    pub imported_ifaces: BTreeMap<(ModulePath, String), String>,
}

impl Tables {
    pub fn interfaces(&self) -> BTreeMap<String, Interface> {
        self.ifaces
            .iter()
            .map(|(k, v)| (k.clone(), v.iface.clone()))
            .collect()
    }
}

// Encoding of the tables in the name tables of a module (ADR 0052). The names start with
// `%`, which no Idris name does, so they never resolve a source reference.
const US: char = '\u{1f}';
const RS: char = '\u{1e}';
const GS: char = '\u{1d}';

pub(super) const TYPE_PREFIX: &str = "%ty:";
pub(super) const TYPEDEF_PREFIX: &str = "%tdef:";
pub(super) const IFACE_PREFIX: &str = "%iface:";
pub(super) const FN_PREFIX: &str = "%fn:";
pub(super) const CTOR_PREFIX: &str = "%ctor:";
pub(super) const REC_PREFIX: &str = "%rec:";
pub(super) const IMPL_PREFIX: &str = "%impl:";

fn enc_constraint(c: &Constraint) -> String {
    std::iter::once(c.iface.clone())
        .chain(c.args.iter().map(Ty::encode))
        .collect::<Vec<_>>()
        .join(&GS.to_string())
}

fn dec_constraint(s: &str) -> Option<Constraint> {
    let mut parts = s.split(GS);
    let iface = parts.next()?.to_owned();
    let args = parts.map(Ty::decode).collect::<Option<Vec<_>>>()?;
    Some(Constraint { iface, args })
}

fn enc_list(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(&RS.to_string())
}

fn dec_list(s: &str) -> Vec<&str> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split(RS).collect()
    }
}

pub(super) fn enc_fn_type(f: &FnType) -> String {
    format!(
        "{}{US}{}",
        f.ty.encode(),
        enc_list(f.constraints.iter().map(enc_constraint))
    )
}

pub(super) fn dec_fn_type(s: &str) -> Option<FnType> {
    let (ty, cs) = s.split_once(US)?;
    Some(FnType {
        ty: Ty::decode(ty)?,
        constraints: dec_list(cs)
            .into_iter()
            .map(dec_constraint)
            .collect::<Option<Vec<_>>>()?,
    })
}

fn enc_typedef(d: &TypeDef) -> Option<String> {
    let ty = d.body_ty.as_ref()?;
    Some(format!(
        "{}{US}{}{US}{}",
        d.ns.dotted(),
        enc_list(d.params.iter().cloned()),
        ty.encode()
    ))
}

fn dec_typedef(s: &str) -> Option<TypeDef> {
    let p: Vec<&str> = s.split(US).collect();
    let [ns_s, params_s, ty_s] = p.as_slice() else {
        return None;
    };
    let ns = if ns_s.is_empty() {
        ModulePath(Vec::new())
    } else {
        ModulePath(ns_s.split('.').map(ToOwned::to_owned).collect())
    };
    Some(TypeDef {
        params: dec_list(params_s).into_iter().map(ToOwned::to_owned).collect(),
        body: None,
        body_ty: Some(Ty::decode(ty_s)?),
        ns,
    })
}

fn enc_record(r: &RecordInfo) -> String {
    [
        r.name.clone(),
        enc_list(r.params.iter().cloned()),
        r.ctor_sym.clone(),
        r.tag.to_string(),
        enc_list(
            r.fields
                .iter()
                .zip(&r.proj_syms)
                .map(|((n, t), p)| format!("{n}{GS}{}{GS}{p}", t.encode())),
        ),
        enc_list(
            r.param_implicits
                .iter()
                .map(|b| if *b { "1" } else { "0" }.to_owned()),
        ),
    ]
    .join(&US.to_string())
}

fn dec_record(s: &str) -> Option<RecordInfo> {
    let p: Vec<&str> = s.split(US).collect();
    let [name, params, ctor_sym, tag, fields, imps] = p.as_slice() else {
        return None;
    };
    let mut fs = Vec::new();
    let mut ps = Vec::new();
    for f in dec_list(fields) {
        let q: Vec<&str> = f.split(GS).collect();
        let [n, t, sym] = q.as_slice() else {
            return None;
        };
        fs.push(((*n).to_owned(), Ty::decode(t)?));
        ps.push((*sym).to_owned());
    }
    let param_list: Vec<String> = dec_list(params).into_iter().map(ToOwned::to_owned).collect();
    let param_implicits: Vec<bool> = dec_list(imps).into_iter().map(|b| b == "1").collect();
    Some(RecordInfo {
        name: (*name).to_owned(),
        param_implicits,
        params: param_list,
        ctor_sym: (*ctor_sym).to_owned(),
        tag: tag.parse().ok()?,
        fields: fs,
        proj_syms: ps,
    })
}

fn enc_iface(i: &IfaceInfo) -> String {
    [
        i.iface.name.clone(),
        enc_list(i.iface.params.iter().cloned()),
        enc_list(i.iface.supers.iter().map(enc_constraint)),
        enc_list(i.iface.methods.iter().zip(&i.defaults).map(|((n, t), d)| {
            format!("{n}{GS}{}{GS}{}", t.encode(), d.clone().unwrap_or_default())
        })),
        i.ctor_sym.clone(),
        i.tag.to_string(),
        enc_list(i.determining.iter().map(ToString::to_string)),
    ]
    .join(&US.to_string())
}

fn dec_iface(s: &str) -> Option<IfaceInfo> {
    let p: Vec<&str> = s.split(US).collect();
    let [name, params, supers, methods, ctor_sym, tag, determining] = p.as_slice() else {
        return None;
    };
    let mut ms = Vec::new();
    let mut ds = Vec::new();
    for m in dec_list(methods) {
        let q: Vec<&str> = m.split(GS).collect();
        let [n, t, d] = q.as_slice() else {
            return None;
        };
        ms.push(((*n).to_owned(), Ty::decode(t)?));
        ds.push((!d.is_empty()).then(|| (*d).to_owned()));
    }
    Some(IfaceInfo {
        iface: Interface {
            name: (*name).to_owned(),
            params: dec_list(params)
                .into_iter()
                .map(ToOwned::to_owned)
                .collect(),
            supers: dec_list(supers)
                .into_iter()
                .map(dec_constraint)
                .collect::<Option<Vec<_>>>()?,
            methods: ms,
        },
        ctor_sym: (*ctor_sym).to_owned(),
        tag: tag.parse().ok()?,
        defaults: ds,
        determining: dec_list(determining)
            .into_iter()
            .map(|d| d.parse().ok())
            .collect::<Option<Vec<_>>>()?,
    })
}

fn enc_instance(i: &Instance) -> String {
    [
        i.iface.clone(),
        enc_list(i.head.iter().map(Ty::encode)),
        enc_list(i.context.iter().map(enc_constraint)),
        i.symbol.clone(),
        i.named.clone().unwrap_or_default(),
    ]
    .join(&US.to_string())
}

fn dec_instance(s: &str) -> Option<Instance> {
    let p: Vec<&str> = s.split(US).collect();
    let [iface, head, context, symbol, named] = p.as_slice() else {
        return None;
    };
    Some(Instance {
        iface: (*iface).to_owned(),
        head: dec_list(head)
            .into_iter()
            .map(Ty::decode)
            .collect::<Option<Vec<_>>>()?,
        context: dec_list(context)
            .into_iter()
            .map(dec_constraint)
            .collect::<Option<Vec<_>>>()?,
        symbol: (*symbol).to_owned(),
        named: (!named.is_empty()).then(|| (*named).to_owned()),
    })
}

fn hidden(name: String, symbol: String, public: bool) -> ExportedName {
    ExportedName {
        name,
        symbol,
        kind: NameKind::Value,
        public,
    }
}

/// Whether a declaration has `export` or `public export` among its visibility options.
pub(super) fn is_exported(decl: &CstNode) -> bool {
    decl.find_all("VisOption")
        .iter()
        .any(|v| v.has_token("export"))
}

fn is_public_data(decl: &CstNode) -> bool {
    decl.child_rule("DataVisOpt")
        .and_then(|v| v.child_rule("VisOption"))
        .is_some_and(|v| v.has_token("public"))
}

fn record_name(rd: &CstNode) -> Option<String> {
    rd.child_rule("RecordBody")?
        .child_rule("DataTypeName")
        .map(|n| n.collect_text().trim().to_owned())
}

fn iface_body(id: &CstNode) -> Option<&CstNode> {
    id.child_rule("IfaceBody")
}

fn iface_decl_name(id: &CstNode) -> Option<String> {
    iface_body(id)?.child_rule("Name").map(clean_idr_name)
}

/// The symbol of the function an implementation lowers to.
pub(super) fn impl_symbol(ns: &ModulePath, index: usize, named: Option<&str>) -> String {
    match named {
        Some(n) => qualified_symbol(ns, &format!("__impl_{n}")),
        None => qualified_symbol(ns, &format!("__impl{index}")),
    }
}

/// The record's constructor: the `constructor` clause, else the hidden `__mk<R>`.
pub(super) fn record_ctor_name(rd: &CstNode, rname: &str) -> String {
    rd.find_first("RecordConstructor")
        .and_then(|rc| rc.child_rule("DataConstructorName"))
        .map(|n| n.collect_text().trim().to_owned())
        .unwrap_or_else(|| format!("__mk{rname}"))
}

/// The explicit fields of a record, in order (`a, b : T` is two fields).
pub(super) fn record_fields(rd: &CstNode) -> Vec<(String, &CstNode)> {
    let mut out = Vec::new();
    for fd in rd.find_all("FieldDecl") {
        if fd.child_rule("LBrace").is_some() {
            continue;
        }
        let Some(fb) = fd.child_rule("FieldBody") else {
            continue;
        };
        let Some(te) = fb.child_rule("TypeExpr") else {
            continue;
        };
        for n in fb.child_rules("Name") {
            out.push((clean_idr_name(n), te));
        }
    }
    out
}

/// A record that the lowering does not support: implicit (`{...}`) fields, or no `where`.
pub(super) fn unsupported_record(rd: &CstNode) -> bool {
    let Some(body) = rd.child_rule("RecordBody") else {
        return true;
    };
    !body.has_token("where")
        || rd
            .find_all("FieldDecl")
            .iter()
            .any(|fd| fd.child_rule("LBrace").is_some())
}

/// An interface that the lowering does not support: one it cannot read. Determining
/// parameters (`| a`) are supported (ADR 0062).
pub(super) fn unsupported_iface(id: &CstNode) -> bool {
    iface_body(id).is_none()
}

/// The positions of the determining parameters (`| a, b`) among the parameters.
fn iface_determining(id: &CstNode, params: &[String]) -> Vec<usize> {
    let Some(body) = iface_body(id).filter(|b| b.has_token("|")) else {
        return Vec::new();
    };
    body.child_rules("Name")
        .into_iter()
        .skip(1)
        .filter_map(|n| {
            let n = clean_idr_name(n);
            params.iter().position(|p| *p == n)
        })
        .collect()
}

/// The method claims and default definitions of an interface body.
pub(super) fn iface_items(id: &CstNode) -> (Vec<(String, &CstNode)>, Vec<&CstNode>) {
    let mut claims = Vec::new();
    let mut defs = Vec::new();
    let Some(blk) = iface_body(id).and_then(|b| b.child_rule("BlockAfter")) else {
        return (claims, defs);
    };
    for td in blk.child_rules("TopDecl") {
        if let Some(lc) = td.child_rule("LocalClaim")
            && let Some(tyd) = lc.child_rule("TyDecls")
            && let Some(te) = tyd.child_rule("TypeExpr")
        {
            for n in tyd.child_rules("Name") {
                claims.push((clean_idr_name(n), te));
            }
        } else if let Some(def) = td.child_rule("Definition") {
            defs.push(def);
        }
    }
    (claims, defs)
}

/// The parameters of an interface: `a` or `(f : Type -> Type)`.
fn iface_params(id: &CstNode) -> Vec<String> {
    let Some(body) = iface_body(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in body.child_rules("IfaceParam") {
        if let Some(n) = p.child_rule("Name") {
            out.push(clean_idr_name(n));
        } else if let Some(b) = p.child_rule("BasicMultiBinder") {
            for u in b.child_rules("UserName") {
                out.push(u.collect_text().trim().to_owned());
            }
        }
    }
    out
}

/// The parts of an implementation header: `[name]`, context, interface name node, heads.
pub(super) struct ImplHeader<'a> {
    pub named: Option<String>,
    pub context: Vec<&'a CstNode>,
    pub iface: &'a CstNode,
    pub heads: Vec<&'a CstNode>,
    pub body: Option<&'a CstNode>,
}

pub(super) fn impl_header(idecl: &CstNode) -> Option<ImplHeader<'_>> {
    let body = idecl.child_rule("ImplBody")?;
    let names = body.child_rules("Name");
    let (named, iface) = if body.child_rule("LBrack").is_some() {
        (Some(clean_idr_name(names.first()?)), *names.get(1)?)
    } else {
        (None, *names.first()?)
    };
    let mut context = Vec::new();
    let mut cur = body.child_rule("Constraints");
    while let Some(c) = cur {
        if let Some(ae) = c.child_rule("AppExpr") {
            context.push(ae);
        }
        cur = c.child_rule("Constraints");
    }
    Some(ImplHeader {
        named,
        context,
        iface,
        heads: body.child_rules("SimpleExpr"),
        body: body.child_rule("BlockAfter"),
    })
}

/// The method definitions of an implementation, grouped by method name, in order.
pub(super) fn impl_defs<'a>(body: Option<&'a CstNode>) -> Vec<(String, Vec<&'a CstNode>)> {
    let mut out: Vec<(String, Vec<&'a CstNode>)> = Vec::new();
    let Some(blk) = body else {
        return out;
    };
    for td in blk.child_rules("TopDecl") {
        if let Some(def) = td.child_rule("Definition")
            && let Some((head, _)) = clause_head_and_arity(def)
        {
            match out.last_mut() {
                Some((h, g)) if *h == head => g.push(def),
                _ => out.push((head, vec![def])),
            }
        }
    }
    out
}

impl LowerCtx {
    /// Register the type names, interfaces, records and implementations that later
    /// declarations refer to, then read every declared type (ADR 0057). `strict` reports
    /// implementations of interfaces that are neither declared nor imported.
    pub(super) fn build_tables(
        &mut self,
        top_decls: &[(ModulePath, &CstNode)],
        strict: bool,
    ) -> Result<(), String> {
        let mut t = Tables::default();
        // Names first, so that declarations can refer to later ones.
        for (ns, td) in top_decls {
            if let Some(dd) = td.child_rule("DataDecl")
                && let Some(n) = dd
                    .child_rule("DataDeclBody")
                    .and_then(|b| b.child_rule("DataTypeName"))
            {
                let name = n.collect_text().trim().to_owned();
                t.types
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            } else if let Some(rd) = td.child_rule("RecordDecl")
                && let Some(name) = record_name(rd)
            {
                t.types
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            } else if let Some(id) = td.child_rule("IfaceDecl")
                && let Some(name) = iface_decl_name(id)
            {
                t.iface_names
                    .insert((ns.clone(), name.clone()), qualified_name(ns, &name));
            }
        }
        self.import_tables(&mut t);
        // Type definitions, so that declared types can unfold them.
        for (i, (ns, td)) in top_decls.iter().enumerate() {
            if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
                && let Some(te) = tyd.child_rule("TypeExpr")
                && returns_type(te)
            {
                for nm in tyd.child_rules("Name") {
                    let raw = clean_idr_name(nm);
                    let defs: Vec<&CstNode> = top_decls[i..]
                        .iter()
                        .filter(|(n2, _)| n2 == ns)
                        .filter_map(|(_, d)| d.child_rule("Definition"))
                        .filter(|d| clause_head_and_arity(d).is_some_and(|(h, _)| h == raw))
                        .collect();
                    t.type_defs
                        .insert((ns.clone(), raw.clone()), type_def_of(&defs, ns));
                }
            }
        }
        let mut impl_index = 0usize;
        for (ns, td) in top_decls {
            self.cur_ns = ns.clone();
            if let Some(dd) = td.child_rule("DataDecl") {
                self.read_data_decl(ns, dd, &mut t);
            } else if let Some(rd) = td.child_rule("RecordDecl") {
                self.read_record_decl(ns, rd, &mut t);
            } else if let Some(id) = td.child_rule("IfaceDecl") {
                self.read_iface_decl(ns, id, &mut t);
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let fty = self.read_fn_type(tyd.child_rule("TypeExpr"), &t);
                let fty = self.block_fn_type(td, fty, &t);
                for nm in tyd.child_rules("Name") {
                    let sym = qualified_symbol(ns, &clean_idr_name(nm));
                    t.fn_types.insert(sym, fty.clone());
                }
            }
        }
        for (ns, td) in top_decls {
            self.cur_ns = ns.clone();
            if let Some(idecl) = td.child_rule("ImplDecl") {
                let index = impl_index;
                impl_index += 1;
                match self.read_impl_decl(ns, idecl, index, &t) {
                    Some(inst) => t.instances.push(inst),
                    None if strict => return Err(unsupported_declaration(idecl)),
                    None => {}
                }
            }
        }
        let td_keys: Vec<(ModulePath, String)> = t.type_defs.keys().cloned().collect();
        for k in td_keys {
            if let Some(def) = t.type_defs.get(&k).cloned()
                && def.body_ty.is_none()
                && let Some(body) = &def.body
            {
                let saved = std::mem::replace(&mut self.cur_ns, def.ns.clone());
                let bset: std::collections::BTreeSet<String> = def.params.iter().cloned().collect();
                let ty = self.read_node_bound(body, &t, 0, &bset);
                self.cur_ns = saved;
                if let Some(entry) = t.type_defs.get_mut(&k) {
                    entry.body_ty = Some(ty);
                }
            }
        }
        self.cur_ns = self.module_path.clone();
        // A declared type with binders gives the arity: its explicit arguments, not
        // its implicit ones (ADR 0057).
        for (key, (sym, arity, _)) in self.mod_fns.iter_mut() {
            if let Some(f) = t.fn_types.get(sym.as_str())
                && let Some(mask) = super::classes::erasure_mask_of(&f.ty)
            {
                *arity = mask.len();
                let mut floats = Vec::new();
                let mut cur = &f.ty;
                while let Ty::Pi {
                    implicit, dom, cod, ..
                } = cur
                {
                    if !implicit {
                        floats.push(matches!(&**dom, Ty::Con(c) if c == "Double"));
                    }
                    cur = cod;
                }
                if let Some(sig) = self.fn_sigs.get_mut(key) {
                    sig.param_is_float = floats;
                }
            }
        }
        self.tables = std::rc::Rc::new(t);
        Ok(())
    }

    /// The tables that the imported modules carry in their name tables.
    fn import_tables(&self, t: &mut Tables) {
        let mut modules: Vec<ModulePath> = self.imports.unqualified.clone();
        for m in self.imports.qualifiers.values() {
            if !modules.contains(m) {
                modules.push(m.clone());
            }
        }
        let mut extra = Vec::new();
        for m in &modules {
            for p in self.names.modules.keys() {
                if p.0.starts_with(&m.0) && p != m && !modules.contains(p) {
                    extra.push(p.clone());
                }
            }
        }
        modules.extend(extra);
        for m in &modules {
            if self.file_modules.contains(m) {
                continue;
            }
            let Some(names) = self.names.names(m) else {
                continue;
            };
            for n in names.iter().filter(|n| n.public) {
                let sym = n.symbol.as_str();
                if let Some(name) = n.name.strip_prefix(TYPE_PREFIX) {
                    t.imported_types
                        .insert((m.clone(), name.to_owned()), sym.to_owned());
                } else if let Some(name) = n.name.strip_prefix(TYPEDEF_PREFIX) {
                    if let Some(def) = dec_typedef(sym) {
                        t.imported_type_defs.insert((m.clone(), name.to_owned()), def);
                    }
                } else if let Some(name) = n.name.strip_prefix(IFACE_PREFIX) {
                    if let Some(info) = dec_iface(sym) {
                        t.imported_ifaces
                            .insert((m.clone(), name.to_owned()), info.iface.name.clone());
                        for (i, (mname, _)) in info.iface.methods.iter().enumerate() {
                            t.methods
                                .entry(mname.clone())
                                .or_default()
                                .push((info.iface.name.clone(), i));
                        }
                        t.ifaces.insert(info.iface.name.clone(), info);
                    }
                } else if let Some(fname) = n.name.strip_prefix(FN_PREFIX) {
                    let fsym = names
                        .iter()
                        .find(|o| {
                            o.name == fname && !matches!(o.kind, NameKind::Constructor { .. })
                        })
                        .map(|o| o.symbol.clone());
                    if let (Some(fsym), Some(f)) = (fsym, dec_fn_type(sym)) {
                        t.fn_types.insert(fsym, f);
                    }
                } else if let Some(cname) = n.name.strip_prefix(CTOR_PREFIX) {
                    let csym = names
                        .iter()
                        .find(|o| o.name == cname && matches!(o.kind, NameKind::Constructor { .. }))
                        .map(|o| o.symbol.clone());
                    if let (Some(csym), Some(f)) = (csym, dec_fn_type(sym)) {
                        t.ctor_types.insert(csym, f);
                    }
                } else if n.name.starts_with(REC_PREFIX) {
                    if let Some(r) = dec_record(sym) {
                        for (f, _) in &r.fields {
                            let e = t.fields.entry(f.clone()).or_default();
                            if !e.contains(&r.name) {
                                e.push(r.name.clone());
                            }
                        }
                        t.ctor_types.insert(
                            r.ctor_sym.clone(),
                            FnType::plain(Ty::arrows(
                                r.fields.iter().map(|(_, t)| t.clone()).collect(),
                                r.ty(),
                            )),
                        );
                        t.records.insert(r.name.clone(), r);
                    }
                } else if n.name.starts_with(IMPL_PREFIX)
                    && let Some(i) = dec_instance(sym)
                    && !t.instances.iter().any(|o| o.symbol == i.symbol)
                {
                    t.instances.push(i);
                }
            }
        }
    }

    /// The hidden names that carry the tables of this file to other inputs.
    pub(super) fn export_tables(
        &self,
        top_decls: &[(ModulePath, &CstNode)],
    ) -> Vec<(ModulePath, ExportedName)> {
        let t = self.tables.clone();
        let mut out = Vec::new();
        let mut impl_index = 0usize;
        for (ns, td) in top_decls {
            if let Some(dd) = td.child_rule("DataDecl")
                && let Some(n) = dd
                    .child_rule("DataDeclBody")
                    .and_then(|b| b.child_rule("DataTypeName"))
            {
                let name = n.collect_text().trim().to_owned();
                let public = is_exported(dd);
                if let Some(q) = t.types.get(&(ns.clone(), name.clone())) {
                    out.push((
                        ns.clone(),
                        hidden(format!("{TYPE_PREFIX}{name}"), q.clone(), public),
                    ));
                }
                let pub_ctors = is_public_data(dd);
                for ((m, cname), (sym, _, _)) in &self.known_ctors {
                    if m == ns
                        && let Some(f) = t.ctor_types.get(sym)
                    {
                        out.push((
                            ns.clone(),
                            hidden(format!("{CTOR_PREFIX}{cname}"), enc_fn_type(f), pub_ctors),
                        ));
                    }
                }
            } else if let Some(rd) = td.child_rule("RecordDecl")
                && let Some(name) = record_name(rd)
                && let Some(q) = t.types.get(&(ns.clone(), name.clone()))
            {
                let public = is_exported(rd);
                out.push((
                    ns.clone(),
                    hidden(format!("{TYPE_PREFIX}{name}"), q.clone(), public),
                ));
                if let Some(r) = t.records.get(q) {
                    out.push((
                        ns.clone(),
                        hidden(format!("{REC_PREFIX}{name}"), enc_record(r), public),
                    ));
                }
            } else if let Some(id) = td.child_rule("IfaceDecl")
                && let Some(name) = iface_decl_name(id)
                && let Some(q) = t.iface_names.get(&(ns.clone(), name.clone()))
                && let Some(info) = t.ifaces.get(q)
            {
                out.push((
                    ns.clone(),
                    hidden(
                        format!("{IFACE_PREFIX}{name}"),
                        enc_iface(info),
                        is_exported(id),
                    ),
                ));
            } else if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let public = is_exported(lc);
                for nm in tyd.child_rules("Name") {
                    let raw = clean_idr_name(nm);
                    if let Some(f) = t.fn_types.get(&qualified_symbol(ns, &raw)) {
                        out.push((
                            ns.clone(),
                            hidden(format!("{FN_PREFIX}{raw}"), enc_fn_type(f), public),
                        ));
                    }
                    if let Some(def) = t.type_defs.get(&(ns.clone(), raw.clone()))
                        && let Some(enc) = enc_typedef(def)
                    {
                        out.push((
                            ns.clone(),
                            hidden(format!("{TYPEDEF_PREFIX}{raw}"), enc, public),
                        ));
                    }
                }
            } else if let Some(idecl) = td.child_rule("ImplDecl") {
                let named = impl_header(idecl).and_then(|h| h.named);
                let sym = impl_symbol(ns, impl_index, named.as_deref());
                impl_index += 1;
                if let Some(inst) = t.instances.iter().find(|i| i.symbol == sym) {
                    out.push((
                        ns.clone(),
                        hidden(
                            format!("{IMPL_PREFIX}{sym}"),
                            enc_instance(inst),
                            is_exported(idecl),
                        ),
                    ));
                }
            }
        }
        out
    }

    fn read_data_decl(&mut self, ns: &ModulePath, dd: &CstNode, t: &mut Tables) {
        let Some(body) = dd.child_rule("DataDeclBody") else {
            return;
        };
        let Some(name) = body
            .child_rule("DataTypeName")
            .map(|n| n.collect_text().trim().to_owned())
        else {
            return;
        };
        let qname = qualified_name(ns, &name);
        if let Some(sd) = body.child_rule("SimpleData") {
            let params: Vec<String> = sd
                .child_rules("Name")
                .into_iter()
                .map(clean_idr_name)
                .collect();
            let result = Ty::apps(
                Ty::Con(qname.clone()),
                params.iter().map(|p| Ty::var(p)).collect(),
            );
            for sc in sd.child_rules("SimpleCon") {
                let Some(dcn) = sc.child_rule("DataConstructorName") else {
                    continue;
                };
                let cname = dcn.collect_text().trim().to_owned();
                let args: Vec<Ty> = sc
                    .child_rules("ArgExpr")
                    .into_iter()
                    .map(|a| self.read_ty(a, t))
                    .collect();
                if let Some((sym, _, _)) = self.known_ctors.get(&(ns.clone(), cname)) {
                    t.ctor_types
                        .insert(sym.clone(), FnType::plain(Ty::arrows(args, result.clone())));
                }
            }
        }
        if let Some(gd) = body.child_rule("GadtData") {
            for cd in gd.find_all("ConDecl") {
                let fty = self.read_fn_type(cd.child_rule("TypeExpr"), t);
                for dcn in cd.child_rules("DataConstructorName") {
                    let cname = dcn.collect_text().trim().to_owned();
                    if let Some((sym, _, _)) = self.known_ctors.get(&(ns.clone(), cname)) {
                        t.ctor_types.insert(sym.clone(), fty.clone());
                    }
                }
            }
        }
    }

    fn read_record_decl(&mut self, ns: &ModulePath, rd: &CstNode, t: &mut Tables) {
        let Some(name) = record_name(rd) else {
            return;
        };
        let qname = qualified_name(ns, &name);
        let mut params = Vec::new();
        let mut param_implicits = Vec::new();
        if let Some(body) = rd.child_rule("RecordBody") {
            for p in body.child_rules("RecordParam") {
                if let Some(u) = p.child_rule("UserName") {
                    params.push(u.collect_text().trim().to_owned());
                    param_implicits.push(false);
                } else {
                    let is_imp = p
                        .child_rule("TypedArg")
                        .is_some_and(|ta| ta.child_rule("LBrace").is_some());
                    for b in p.find_all("BinderName") {
                        params.push(b.collect_text().trim().to_owned());
                        param_implicits.push(is_imp);
                    }
                }
            }
        }
        let fields: Vec<(String, Ty)> = record_fields(rd)
            .into_iter()
            .map(|(n, te)| (n, self.read_ty(te, t)))
            .collect();
        let cname = record_ctor_name(rd, &name);
        let Some((ctor_sym, tag, _)) = self.known_ctors.get(&(ns.clone(), cname)).cloned() else {
            return;
        };
        let rns = ns.child(&name);
        let info = RecordInfo {
            name: qname.clone(),
            params,
            param_implicits,
            ctor_sym: ctor_sym.clone(),
            tag,
            proj_syms: fields
                .iter()
                .map(|(f, _)| qualified_symbol(&rns, f))
                .collect(),
            fields,
        };
        t.ctor_types.insert(
            ctor_sym,
            FnType::plain(Ty::arrows(
                info.fields.iter().map(|(_, t)| t.clone()).collect(),
                info.ty(),
            )),
        );
        for (f, _) in &info.fields {
            let e = t.fields.entry(f.clone()).or_default();
            if !e.contains(&qname) {
                e.push(qname.clone());
            }
        }
        t.records.insert(qname, info);
    }

    fn read_iface_decl(&mut self, ns: &ModulePath, id: &CstNode, t: &mut Tables) {
        let Some(name) = iface_decl_name(id) else {
            return;
        };
        let qname = qualified_name(ns, &name);
        let params = iface_params(id);
        let determining = iface_determining(id, &params);
        let mut supers = Vec::new();
        let mut cur = iface_body(id).and_then(|b| b.child_rule("Constraints"));
        while let Some(c) = cur {
            if let Some(ae) = c.child_rule("AppExpr")
                && let Some(con) = self.read_constraint(ae, t)
            {
                supers.push(con);
            }
            cur = c.child_rule("Constraints");
        }
        let (claims, defs) = iface_items(id);
        let methods: Vec<(String, Ty)> = claims
            .iter()
            .map(|(n, te)| (n.clone(), self.read_fn_type(Some(te), t).ty))
            .collect();
        let defaults = methods
            .iter()
            .map(|(m, _)| {
                defs.iter()
                    .any(|d| clause_head_and_arity(d).is_some_and(|(h, _)| h == *m))
                    .then(|| qualified_symbol(&ns.child(&name), &format!("__default_{m}")))
            })
            .collect();
        let dict_ctor = format!("__dict{name}");
        let Some((ctor_sym, tag, _)) = self.known_ctors.get(&(ns.clone(), dict_ctor)).cloned()
        else {
            return;
        };
        for (i, (m, _)) in methods.iter().enumerate() {
            t.methods
                .entry(m.clone())
                .or_default()
                .push((qname.clone(), i));
        }
        t.ifaces.insert(
            qname.clone(),
            IfaceInfo {
                iface: Interface {
                    name: qname,
                    params,
                    supers,
                    methods,
                },
                ctor_sym,
                tag,
                defaults,
                determining,
            },
        );
    }

    fn read_impl_decl(
        &mut self,
        ns: &ModulePath,
        idecl: &CstNode,
        index: usize,
        t: &Tables,
    ) -> Option<Instance> {
        let h = impl_header(idecl)?;
        if idecl.find_first("ImplBody")?.has_token("using") {
            return None;
        }
        let iface = self.lookup_iface(&clean_idr_name(h.iface), t)?;
        let head: Vec<Ty> = h.heads.iter().map(|n| self.read_ty(n, t)).collect();
        let context = h
            .context
            .iter()
            .map(|c| self.read_constraint(c, t))
            .collect::<Option<Vec<_>>>()?;
        Some(Instance {
            iface,
            head,
            context,
            symbol: impl_symbol(ns, index, h.named.as_deref()),
            named: h.named,
        })
    }

    /// The qualified name of an interface named `raw` from the current namespace.
    pub(super) fn lookup_iface(&self, raw: &str, t: &Tables) -> Option<String> {
        if let Some((q, name)) = split_qualified(raw) {
            let m = self.qualifier_module(q)?;
            return t
                .iface_names
                .get(&(m.clone(), name.to_owned()))
                .or_else(|| t.imported_ifaces.get(&(m, name.to_owned())))
                .cloned();
        }
        for m in self.cur_ns.ancestors() {
            if let Some(q) = t.iface_names.get(&(m, raw.to_owned())) {
                return Some(q.clone());
            }
        }
        t.iface_names
            .iter()
            .chain(t.imported_ifaces.iter())
            .find(|((_, n), _)| n == raw)
            .map(|(_, q)| q.clone())
    }

    /// The qualified name of a data or record type named `raw` from the current namespace.
    pub(super) fn lookup_type(&self, raw: &str, t: &Tables) -> Option<String> {
        if let Some((q, name)) = split_qualified(raw) {
            let m = self.qualifier_module(q)?;
            return t
                .types
                .get(&(m.clone(), name.to_owned()))
                .or_else(|| t.imported_types.get(&(m, name.to_owned())))
                .cloned();
        }
        for m in self.cur_ns.ancestors() {
            if let Some(q) = t.types.get(&(m, raw.to_owned())) {
                return Some(q.clone());
            }
        }
        t.types
            .iter()
            .chain(t.imported_types.iter())
            .find(|((_, n), _)| n == raw)
            .map(|(_, q)| q.clone())
    }

    /// A constraint `I t1 ... tn` written as an application.
    pub(super) fn read_constraint(&mut self, ae: &CstNode, t: &Tables) -> Option<Constraint> {
        let head = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.find_first("Name"))?;
        let iface = self.lookup_iface(&clean_idr_name(head), t)?;
        let args = ae
            .child_rules("ArgExpr")
            .into_iter()
            .map(|a| self.read_ty(a, t))
            .collect();
        Some(Constraint { iface, args })
    }

    /// A declared type with its leading constraints.
    pub(super) fn read_fn_type(&mut self, te: Option<&CstNode>, t: &Tables) -> FnType {
        let Some(te) = te else {
            return FnType::plain(Ty::Undetermined);
        };
        let mut constraints = Vec::new();
        let bound = BTreeSet::new();
        let ty = self.read_te(te, t, &mut Some(&mut constraints), 0, &bound);
        FnType { ty, constraints }
    }

    /// A type written in any expression node.
    pub(super) fn read_ty(&mut self, node: &CstNode, t: &Tables) -> Ty {
        self.read_node(node, t, 0)
    }

    fn read_node(&mut self, node: &CstNode, t: &Tables, depth: usize) -> Ty {
        self.read_node_bound(node, t, depth, &BTreeSet::new())
    }

    fn read_te(
        &mut self,
        te: &CstNode,
        t: &Tables,
        constraints: &mut Option<&mut Vec<Constraint>>,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if let Some(b) = te.child_rule("Binder") {
            return self.read_binder(b, t, constraints, depth, bound);
        }
        let Some(e) = te.child_rule("Expr") else {
            return Ty::Undetermined;
        };
        let sym = te
            .child_rule("BindSymbol")
            .map(|b| b.collect_text().trim().to_owned());
        let rest = te.child_rule("TypeExpr");
        match (sym.as_deref(), rest) {
            (Some("=>"), Some(rest)) => {
                let cs = self.read_constraints_expr_bound(e, t, bound);
                match constraints {
                    Some(v) => {
                        v.extend(cs);
                        self.read_te(rest, t, constraints, depth, bound)
                    }
                    None => self.read_te(rest, t, &mut None, depth, bound),
                }
            }
            (Some("->"), Some(rest)) => {
                let dom = self.read_node_bound(e, t, depth, bound);
                let cod = self.read_te(rest, t, constraints, depth, bound);
                Ty::arrow(dom, cod)
            }
            _ => self.read_node_bound(e, t, depth, bound),
        }
    }

    /// `C a` or `(C a, D b)` before `=>`.
    pub(super) fn read_constraints_expr(&mut self, e: &CstNode, t: &Tables) -> Vec<Constraint> {
        self.read_constraints_expr_bound(e, t, &BTreeSet::new())
    }

    fn read_constraints_expr_bound(
        &mut self,
        e: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Vec<Constraint> {
        let Some(ae) = single_app_expr(e) else {
            return Vec::new();
        };
        if ae.child_rule("ArgExpr").is_some() {
            return self.read_constraint_bound(ae, t, bound).into_iter().collect();
        }
        if let Some(be) = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.child_rule("SimplerExpr"))
            .and_then(|s| s.child_rule("BracketedExpr"))
        {
            let mut tes: Vec<&CstNode> = be.child_rules("TypeExpr");
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
            {
                tes.extend(net.child_rules("TypeExpr"));
            }
            return tes
                .into_iter()
                .filter_map(|te| te.child_rule("Expr").and_then(single_app_expr))
                .filter_map(|ae| self.read_constraint_bound(ae, t, bound))
                .collect();
        }
        Vec::new()
    }

    fn read_constraint_bound(
        &mut self,
        ae: &CstNode,
        t: &Tables,
        bound: &BTreeSet<String>,
    ) -> Option<Constraint> {
        let head = ae
            .child_rule("SimpleExpr")
            .and_then(|s| s.find_first("Name"))?;
        let iface = self.lookup_iface(&clean_idr_name(head), t)?;
        let args = ae
            .child_rules("ArgExpr")
            .into_iter()
            .map(|a| self.read_node_bound(a, t, 0, bound))
            .collect();
        Some(Constraint { iface, args })
    }

    fn read_binder(
        &mut self,
        b: &CstNode,
        t: &Tables,
        constraints: &mut Option<&mut Vec<Constraint>>,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        let Some(pi) = b.children.iter().find(|c| !c.is_token) else {
            return Ty::Undetermined;
        };
        if pi.kind == "Forall" {
            let Some(rest) = pi
                .child_rule("TypeExpr")
                .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"))
            else {
                return Ty::Undetermined;
            };
            let mut inner_bound = bound.clone();
            let names: Vec<String> = pi
                .child_rules("UserName")
                .into_iter()
                .map(|n| n.collect_text().trim().to_owned())
                .collect();
            for n in &names {
                inner_bound.insert(n.clone());
            }
            let cod = self.read_te(rest, t, constraints, depth, &inner_bound);
            return names.into_iter().rev().fold(cod, |acc, n| Ty::Pi {
                name: (n != "_").then_some(n),
                implicit: true,
                quantity: Quantity::Zero,
                dom: Box::new(Ty::con("Type")),
                cod: Box::new(acc),
            });
        }
        let (mut implicit, auto) = match pi.kind.as_str() {
            "ImplicitPi" => (true, false),
            "ExplicitPi" => {
                let is_fat = pi
                    .child_rule("BindSymbol")
                    .is_some_and(|bs| bs.collect_text().trim() == "=>");
                (is_fat, is_fat)
            }
            "AutoImplicitPi" => (true, true),
            _ => return Ty::Undetermined,
        };
        let Some(pbl) = pi.child_rule("PiBindListName") else {
            return Ty::Undetermined;
        };
        let Some(rest) = pi
            .child_rule("TypeExpr")
            .or_else(|| pi.children.iter().rfind(|c| c.kind == "TypeExpr"))
        else {
            return Ty::Undetermined;
        };
        let quantity = match pbl
            .child_rule("Multiplicity")
            .map(|m| m.collect_text().trim().to_owned())
            .as_deref()
        {
            Some("0") => Quantity::Zero,
            Some("1") => Quantity::One,
            _ => Quantity::Many,
        };
        let dom_te = pbl.child_rule("TypeExpr");
        if auto && quantity != Quantity::Zero {
            if let (Some(v), Some(dte)) = (constraints.as_deref_mut(), dom_te)
                && let Some(e) = dte.child_rule("Expr")
            {
                let cs = self.read_constraints_expr_bound(e, t, bound);
                if !cs.is_empty() {
                    v.extend(cs);
                    return self.read_te(rest, t, constraints, depth, bound);
                }
            }
            implicit = true;
        }
        let dom = dom_te.map_or(Ty::Undetermined, |d| {
            self.read_te(d, t, &mut None, depth, bound)
        });
        let names: Vec<String> = pbl
            .child_rules("BinderName")
            .into_iter()
            .map(|n| n.collect_text().trim().to_owned())
            .collect();
        let mut inner_bound = bound.clone();
        for n in &names {
            if n != "_" {
                inner_bound.insert(n.clone());
            }
        }
        let cod = self.read_te(rest, t, constraints, depth, &inner_bound);
        names.into_iter().rev().fold(cod, |acc, n| Ty::Pi {
            name: (n != "_").then_some(n),
            implicit,
            quantity,
            dom: Box::new(dom.clone()),
            cod: Box::new(acc),
        })
    }

    fn read_node_bound(
        &mut self,
        node: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if depth > 16 {
            return Ty::Undetermined;
        }
        match node.kind.as_str() {
            "TypeExpr" => self.read_te(node, t, &mut None, depth, bound),
            "Expr" => match node.child_rule("OpExpr") {
                Some(oe) => self.read_node_bound(oe, t, depth, bound),
                None => Ty::Undetermined,
            },
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.read_node_bound(b, t, depth, bound),
                None => Ty::Undetermined,
            },
            "OpExprBase" => {
                let Some(ae) = node.child_rule("AppExpr") else {
                    return Ty::Undetermined;
                };
                let lhs = self.read_node_bound(ae, t, depth, bound);
                let Some(tail) = node.child_rule("OpTail") else {
                    return lhs;
                };
                match (tail.child_rule("IOperator"), tail.child_rule("Expr")) {
                    (Some(op), Some(e)) => {
                        let op = op.collect_text().trim().to_owned();
                        if op == "=" {
                            return Ty::Undetermined;
                        }
                        let rhs = self.read_node_bound(e, t, depth, bound);
                        Ty::apps(Ty::Con(op), vec![lhs, rhs])
                    }
                    _ => Ty::Undetermined,
                }
            }
            "AppExpr" => {
                let Some(se) = node.child_rule("SimpleExpr") else {
                    return Ty::Undetermined;
                };
                let args: Vec<&CstNode> = node
                    .child_rules("ArgExpr")
                    .into_iter()
                    .filter(|a| a.child_rule("SimpleExpr").is_some())
                    .collect();
                if let Some(nm) = simple_name(se) {
                    let raw = clean_idr_name(nm);
                    if !bound.contains(&raw)
                        && let Some(def) = self.lookup_type_def(&raw, t)
                    {
                        let arg_tys: Vec<Ty> = args
                            .iter()
                            .map(|a| self.read_node_bound(a, t, depth + 1, bound))
                            .collect();
                        return self.unfold_type_def(&def, arg_tys, t, depth);
                    }
                    let arg_tys: Vec<Ty> = args
                        .iter()
                        .map(|a| self.read_node_bound(a, t, depth, bound))
                        .collect();
                    if let Some(q) = self.lookup_type(&raw, t)
                        && let Some(r) = t.records.get(&q)
                        && r.param_implicits.iter().any(|b| *b)
                        && arg_tys.len() < r.params.len()
                    {
                        let explicit_count = r.param_implicits.iter().filter(|b| !**b).count();
                        if arg_tys.len() <= explicit_count {
                            let mut full = Vec::with_capacity(r.params.len());
                            let mut it = arg_tys.into_iter();
                            for is_imp in &r.param_implicits {
                                if *is_imp {
                                    full.push(Ty::Undetermined);
                                } else if let Some(a) = it.next() {
                                    full.push(a);
                                }
                            }
                            return Ty::apps(Ty::Con(q), full);
                        }
                    }
                    if !args.is_empty()
                        && !bound.contains(&raw)
                        && self.lookup_type(&raw, t).is_none()
                        && self.is_known_fn(nm, &raw)
                    {
                        return Ty::apps(Ty::Con(format!("%fn:{raw}")), arg_tys);
                    }
                    let head = self.read_node_bound(se, t, depth, bound);
                    return Ty::apps(head, arg_tys);
                }
                let head = self.read_node_bound(se, t, depth, bound);
                let arg_tys = args
                    .iter()
                    .map(|a| self.read_node_bound(a, t, depth, bound))
                    .collect();
                Ty::apps(head, arg_tys)
            }
            "ArgExpr" => match node.child_rule("SimpleExpr") {
                Some(se) => self.read_node_bound(se, t, depth, bound),
                None => Ty::Undetermined,
            },
            "SimpleExpr" => {
                if node.child_rule("PostfixProj").is_some() {
                    return Ty::Undetermined;
                }
                match node.child_rule("SimplerExpr") {
                    Some(s) => self.read_node_bound(s, t, depth, bound),
                    None => Ty::Undetermined,
                }
            }
            "SimplerExpr" => {
                if let Some(a) = node.child_rule("Atom") {
                    return self.read_atom(a, t, depth, bound);
                }
                if let Some(be) = node.child_rule("BracketedExpr") {
                    let mut tes: Vec<&CstNode> = be.child_rules("TypeExpr");
                    if let Some(net) = be
                        .child_rule("Tuple")
                        .and_then(|x| x.child_rule("NonEmptyTuple"))
                        .or_else(|| be.child_rule("NonEmptyTuple"))
                    {
                        tes.extend(net.child_rules("TypeExpr"));
                    }
                    if be.child_rule("IOperator").is_some() || be.child_rule("DPairType").is_some()
                    {
                        return Ty::Undetermined;
                    }
                    let tys: Vec<Ty> = tes
                        .iter()
                        .map(|te| self.read_node_bound(te, t, depth, bound))
                        .collect();
                    return tuple_ty(tys);
                }
                if let Some(sl) = node.child_rule("StrLit") {
                    let txt = sl.collect_text();
                    let inner = txt
                        .trim()
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or("");
                    return Ty::Lit(Literal::Str(inner.to_owned()));
                }
                Ty::Undetermined
            }
            "Atom" => self.read_atom(node, t, depth, bound),
            _ => Ty::Undetermined,
        }
    }

    fn is_known_fn(&mut self, nm: &CstNode, raw: &str) -> bool {
        if self
            .file_modules
            .iter()
            .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            return true;
        }
        matches!(
            self.resolve(nm, raw, &BTreeMap::new()),
            Ok(super::Resolved::Fn { .. })
        )
    }

    fn read_atom(
        &mut self,
        a: &CstNode,
        t: &Tables,
        depth: usize,
        bound: &BTreeSet<String>,
    ) -> Ty {
        if a.has_token("Type") {
            return Ty::con("Type");
        }
        if let Some(c) = a.child_rule("Constant") {
            if let Some(p) = c.child_rule("PrimType") {
                return Ty::Con(p.collect_text().trim().to_owned());
            }
            let txt = c.collect_text();
            if let Ok(i) = super::parse_idr_int(txt.trim()) {
                return Ty::Lit(Literal::Int(i));
            }
            return Ty::Undetermined;
        }
        let Some(nm) = a.child_rule("Name") else {
            return Ty::Undetermined;
        };
        let raw = clean_idr_name(nm);
        let last = raw.rsplit('.').next().unwrap_or(&raw);
        if !bound.contains(&raw)
            && let Some(def) = self.lookup_type_def(&raw, t)
        {
            return self.unfold_type_def(&def, Vec::new(), t, depth);
        }
        if last.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !raw.contains('.') {
            return Ty::Var(raw);
        }
        match self.lookup_type(&raw, t) {
            Some(q) => Ty::Con(q),
            None => Ty::Con(builtin_type_name(last)),
        }
    }

    fn lookup_type_def(&self, raw: &str, t: &Tables) -> Option<TypeDef> {
        if let Some((q, name)) = split_qualified(raw) {
            let m = self.qualifier_module(q)?;
            return t
                .type_defs
                .get(&(m.clone(), name.to_owned()))
                .or_else(|| t.imported_type_defs.get(&(m, name.to_owned())))
                .cloned();
        }
        if let Some(d) = self
            .cur_ns
            .ancestors()
            .find_map(|m| t.type_defs.get(&(m, raw.to_owned())).cloned())
        {
            return Some(d);
        }
        for m in &self.imports.unqualified {
            if let Some(d) = t.imported_type_defs.get(&(m.clone(), raw.to_owned())) {
                return Some(d.clone());
            }
        }
        None
    }

    /// One step of unfolding: a one-clause definition whose result, with the arguments
    /// substituted, is a constructor application. Anything else is undetermined.
    fn unfold_type_def(&mut self, def: &TypeDef, args: Vec<Ty>, t: &Tables, depth: usize) -> Ty {
        if args.len() != def.params.len() {
            return Ty::Undetermined;
        }
        let ty = if let Some(bty) = &def.body_ty {
            bty.clone()
        } else {
            let Some(body) = &def.body else {
                return Ty::Undetermined;
            };
            let saved = std::mem::replace(&mut self.cur_ns, def.ns.clone());
            let bset: BTreeSet<String> = def.params.iter().cloned().collect();
            let ty = self.read_node_bound(body, t, depth + 1, &bset);
            self.cur_ns = saved;
            ty
        };
        let map: BTreeMap<String, Ty> = def.params.iter().cloned().zip(args).collect();
        let ty = ty.subst_vars(&map);
        match ty.spine().0 {
            Ty::Con(_) => ty,
            _ => Ty::Undetermined,
        }
    }
}

/// `A.B` + `T` -> `A.B.T`.
pub(super) fn qualified_name(ns: &ModulePath, name: &str) -> String {
    if ns.0.is_empty() {
        name.to_owned()
    } else {
        format!("{}.{name}", ns.dotted())
    }
}

/// Builtin type names written differently in the source.
fn builtin_type_name(n: &str) -> String {
    match n {
        "Unit" => "Unit".to_owned(),
        other => other.to_owned(),
    }
}

/// `()` is `Unit`; `(a, b, c)` is `Pair a (Pair b c)`.
pub(super) fn tuple_ty(mut tys: Vec<Ty>) -> Ty {
    match tys.len() {
        0 => Ty::con("Unit"),
        1 => tys.pop().unwrap_or(Ty::Undetermined),
        _ => {
            let last = tys.pop().unwrap_or(Ty::Undetermined);
            tys.into_iter()
                .rev()
                .fold(last, |acc, a| Ty::apps(Ty::con("Pair"), vec![a, acc]))
        }
    }
}

fn returns_type(te: &CstNode) -> bool {
    let txt = te.collect_text();
    txt.rsplit("->").next().is_some_and(|r| r.trim() == "Type")
}

fn type_def_of(defs: &[&CstNode], ns: &ModulePath) -> TypeDef {
    let none = TypeDef {
        params: Vec::new(),
        body: None,
        body_ty: None,
        ns: ns.clone(),
    };
    let [def] = defs else {
        return none;
    };
    let Some(ca) = def.child_rule("ClauseAt") else {
        return none;
    };
    let Some(ae) = ca
        .child_rule("OpExpr")
        .and_then(|o| o.child_rule("OpExprBase"))
        .and_then(|o| o.child_rule("AppExpr"))
    else {
        return none;
    };
    let mut params = Vec::new();
    for a in ae.child_rules("ArgExpr") {
        let txt = a.collect_text().trim().to_owned();
        if !txt.starts_with(|c: char| c.is_ascii_lowercase()) || txt.contains(' ') {
            return none;
        }
        params.push(txt);
    }
    let Some(body) = ca
        .child_rule("ParseRHS")
        .filter(|r| r.child_rule("WhereBlock").is_none())
        .and_then(|r| r.child_rule("TypeExpr"))
    else {
        return none;
    };
    TypeDef {
        params,
        body: Some(body.clone()),
        body_ty: None,
        ns: ns.clone(),
    }
}

fn single_app_expr(e: &CstNode) -> Option<&CstNode> {
    let oeb = e.child_rule("OpExpr")?.child_rule("OpExprBase")?;
    if oeb.child_rule("OpTail").is_some() {
        return None;
    }
    oeb.child_rule("AppExpr")
}

/// The name of a `SimpleExpr` that is a plain name.
pub(super) fn simple_name(se: &CstNode) -> Option<&CstNode> {
    if se.child_rule("PostfixProj").is_some() {
        return None;
    }
    se.child_rule("SimplerExpr")?
        .child_rule("Atom")?
        .child_rule("Name")
}
