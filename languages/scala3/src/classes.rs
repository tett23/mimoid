//! Class, trait, enum, and top-level `val`/`var`/`lazy val` metadata & runtime wiring (ADR 0070).

use mimoid::builtins::UNSUPPORTED_BUILTIN;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendHandler, FrontendValType, HandlerKind, PrimOp,
};
use mimoid_lang_common::ir::{
    app, case_expr, clean_sym, ctor_hash, handle_expr, let_in, make_con, perform, prim,
    resume_expr, rt_host_effect, rt_putstr_host_effect, unit, var,
};
use mimoid_lang_common::names::{
    ExportedName, ModulePath, NameEnv, NameKind, qualified_symbol, symbol_name,
};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

pub const CLASS_META_PREFIX: &str = "%class:";
pub const ANON_MEMBER_PREFIX: &str = "%anon_member:";
pub const VAL_META_PREFIX: &str = "%val:";
pub const VAL_INIT_SUFFIX: &str = "%init";
pub const VAL_GET_OP_SUFFIX: &str = "%get";
pub const VAL_SET_OP_SUFFIX: &str = "%set";
pub const OBJ_INST_SUFFIX: &str = "__instance";
pub const OBJ_META_SUFFIX: &str = "__obj";

/// Key used for `ClassKind::Object` entries in `class_metas` and emitted runtime helpers so a
/// companion `object` never collides with a `class` or `trait` sharing the same symbol.
pub fn obj_meta_key(sym: &str) -> String {
    format!("{sym}{OBJ_META_SUFFIX}")
}

pub const TAG_NONE: u32 = 102;
pub const TAG_SOME: u32 = 103;
pub const TAG_INST: u32 = 107;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    CaseClass,
    Trait,
    Object,
    Enum,
}

impl ClassKind {
    fn tag_str(self) -> &'static str {
        match self {
            Self::Class => "C",
            Self::CaseClass => "K",
            Self::Trait => "T",
            Self::Object => "O",
            Self::Enum => "E",
        }
    }

    fn from_tag(s: &str) -> Option<Self> {
        match s {
            "C" => Some(Self::Class),
            "K" => Some(Self::CaseClass),
            "T" => Some(Self::Trait),
            "O" => Some(Self::Object),
            "E" => Some(Self::Enum),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalaValKind {
    Val,
    Var,
    LazyVal,
}

impl ScalaValKind {
    pub fn encode(self, is_float: bool, is_array: bool, is_str: bool) -> String {
        let k = match self {
            Self::Val => 'v',
            Self::Var => 'm',
            Self::LazyVal => 'l',
        };
        let b = |v: bool| if v { '1' } else { '0' };
        format!("{k}:{}:{}:{}", b(is_float), b(is_array), b(is_str))
    }

    pub fn decode(s: &str) -> Option<(Self, bool, bool, bool)> {
        let mut parts = s.split(':');
        let k = match parts.next()? {
            "v" => Self::Val,
            "m" => Self::Var,
            "l" => Self::LazyVal,
            _ => return None,
        };
        let flt = parts.next()? == "1";
        let arr = parts.next()? == "1";
        let str_ty = parts.next()? == "1";
        Some((k, flt, arr, str_ty))
    }
}

#[derive(Debug, Clone)]
pub struct ClassFieldMeta {
    pub name: String,
    pub is_var: bool,
    pub is_lazy: bool,
    pub is_float: bool,
    pub is_array: bool,
    pub is_str: bool,
    pub has_init: bool,
    pub has_default: bool,
    /// The text of the type, empty when it is not known.
    pub ty: String,
}

/// The mark before the type of a field that holds the closure of an argument given by name.
pub(crate) const BY_NAME: &str = "=>";

impl ClassFieldMeta {
    /// Whether the field holds a closure that computes its value at each use (ADR 0298).
    pub(crate) fn is_by_name(&self) -> bool {
        self.ty.starts_with(BY_NAME)
    }

    /// The text of the type of the value of the field.
    pub(crate) fn value_type(&self) -> &str {
        self.ty.strip_prefix(BY_NAME).unwrap_or(&self.ty)
    }
}

#[derive(Debug, Clone)]
pub struct ClassMethodMeta {
    pub name: String,
    pub arity: usize,
    pub is_abstract: bool,
    pub ret_float: bool,
    pub ret_class: Option<String>,
    pub param_lists: Vec<usize>,
    pub param_types: Vec<mimoid_lang_common::types::Ty>,
    /// The text of the result type, empty when it is not written.
    pub ret_ty: String,
    /// Whether the only parameter is an `Any`, like that of the `equals` that `==` calls.
    pub takes_any: bool,
}

#[derive(Debug, Clone)]
pub struct ScalaClassMeta {
    pub symbol: String,
    pub module_path: ModulePath,
    pub kind: ClassKind,
    pub parent_refs: Vec<Vec<String>>,
    pub ctor_params: Vec<ClassFieldMeta>,
    /// Parameter types of auxiliary constructors, in declaration order.
    pub auxiliary: Vec<Vec<mimoid_lang_common::types::Ty>>,
    pub body_fields: Vec<ClassFieldMeta>,
    pub methods: Vec<ClassMethodMeta>,
    pub enum_cases: Vec<(String, u32, usize)>,
    pub has_body_defs: bool,
    /// Immediate enclosing class/trait symbol when nested inside a class or trait (ADR 0485).
    pub outer_class: Option<String>,
}

impl ScalaClassMeta {
    pub fn runtime_sym(&self) -> String {
        if self.kind == ClassKind::Object {
            obj_meta_key(&self.symbol)
        } else {
            self.symbol.clone()
        }
    }

    pub fn to_exported(&self) -> ExportedName {
        ExportedName {
            name: format!("{CLASS_META_PREFIX}{}", self.runtime_sym()),
            symbol: self.encode(),
            kind: NameKind::Value,
            public: false,
        }
    }

    fn encode(&self) -> String {
        let mut out = String::new();
        out.push_str(self.kind.tag_str());
        out.push('|');
        out.push_str(&self.symbol);
        out.push('|');
        out.push_str(&self.module_path.0.join("."));
        out.push('|');
        out.push(if self.has_body_defs { '1' } else { '0' });
        out.push('|');
        let parents: Vec<String> = self.parent_refs.iter().map(|p| p.join(".")).collect();
        out.push_str(&parents.join(","));
        out.push('|');
        out.push_str(&encode_fields(&self.ctor_params));
        out.push('|');
        out.push_str(&encode_fields(&self.body_fields));
        out.push('|');
        out.push_str(&encode_methods(&self.methods));
        out.push('|');
        let cases: Vec<String> = self
            .enum_cases
            .iter()
            .map(|(s, t, a)| format!("{s}:{t}:{a}"))
            .collect();
        out.push_str(&cases.join(","));
        out.push('|');
        out.push_str(self.outer_class.as_deref().unwrap_or(""));
        for params in &self.auxiliary {
            out.push('|');
            let ty = mimoid_lang_common::types::Ty::arrows(
                params.clone(),
                mimoid_lang_common::types::Ty::con("Unit"),
            );
            out.push_str(&escape_type_text(&ty.encode()));
        }
        out
    }

    pub fn decode(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('|').collect();
        if parts.len() < 10 {
            return None;
        }
        let kind = ClassKind::from_tag(parts[0])?;
        let symbol = parts[1].to_owned();
        let module_path = ModulePath::from_dotted(parts[2]);
        let has_body_defs = parts[3] == "1";
        let parent_refs = parts[4]
            .split(',')
            .filter(|p| !p.is_empty())
            .map(|p| p.split('.').map(ToOwned::to_owned).collect())
            .collect();
        let ctor_params = decode_fields(parts[5]);
        let body_fields = decode_fields(parts[6]);
        let methods = decode_methods(parts[7]);
        let enum_cases = parts[8]
            .split(',')
            .filter(|c| !c.is_empty())
            .filter_map(|c| {
                let mut sp = c.split(':');
                let sym = sp.next()?.to_owned();
                let tag = sp.next()?.parse().ok()?;
                let arity = sp.next()?.parse().ok()?;
                Some((sym, tag, arity))
            })
            .collect();
        let outer_class = (!parts[9].is_empty()).then(|| parts[9].to_owned());
        Some(Self {
            symbol,
            module_path,
            kind,
            parent_refs,
            ctor_params,
            auxiliary: parts[10..]
                .iter()
                .map(|s| {
                    let mut ty = mimoid_lang_common::types::Ty::decode(&unescape_type_text(s))?;
                    let mut params = Vec::new();
                    while let mimoid_lang_common::types::Ty::Pi { dom, cod, .. } = ty {
                        params.push(*dom);
                        ty = *cod;
                    }
                    Some(params)
                })
                .collect::<Option<_>>()?,
            body_fields,
            methods,
            enum_cases,
            has_body_defs,
            outer_class,
        })
    }

    /// Runtime functions needed when lowering this class/trait/object as an `_Inst`.
    pub fn emits_class_runtime(&self) -> bool {
        match self.kind {
            ClassKind::Class => true,
            ClassKind::Trait => self.has_body_defs || !self.parent_refs.is_empty(),
            ClassKind::Object => !self.parent_refs.is_empty(),
            ClassKind::CaseClass | ClassKind::Enum => false,
        }
    }
}

/// The separators of the encoding can be part of a type.
const TYPE_ESCAPES: [(&str, &str); 3] = [(",", "\u{1}"), ("|", "\u{2}"), (":", "\u{3}")];

fn escape_type_text(ty: &str) -> String {
    TYPE_ESCAPES
        .iter()
        .fold(ty.to_owned(), |t, (c, e)| t.replace(c, e))
}

fn unescape_type_text(ty: &str) -> String {
    TYPE_ESCAPES
        .iter()
        .fold(ty.to_owned(), |t, (c, e)| t.replace(e, c))
}

fn encode_fields(fields: &[ClassFieldMeta]) -> String {
    fields
        .iter()
        .map(|f| {
            let b = |v: bool| if v { '1' } else { '0' };
            format!(
                "{}:{}{}{}{}{}{}{}",
                f.name,
                b(f.is_var),
                b(f.is_lazy),
                b(f.is_float),
                b(f.is_array),
                b(f.has_init),
                b(f.has_default),
                escape_type_text(&f.ty),
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_fields(s: &str) -> Vec<ClassFieldMeta> {
    s.split(',')
        .filter(|f| !f.is_empty())
        .filter_map(|f| {
            let (name, flags) = f.split_once(':')?;
            let bytes = flags.as_bytes();
            if bytes.len() < 6 {
                return None;
            }
            Some(ClassFieldMeta {
                name: name.to_owned(),
                is_var: bytes[0] == b'1',
                is_lazy: bytes[1] == b'1',
                is_float: bytes[2] == b'1',
                is_array: bytes[3] == b'1',
                is_str: flags.get(6..) == Some("String"),
                has_init: bytes[4] == b'1',
                has_default: bytes[5] == b'1',
                ty: unescape_type_text(flags.get(6..).unwrap_or_default()),
            })
        })
        .collect()
}

fn encode_methods(methods: &[ClassMethodMeta]) -> String {
    methods
        .iter()
        .map(|m| {
            let pl: Vec<String> = m.param_lists.iter().map(usize::to_string).collect();
            let rc = m.ret_class.as_deref().unwrap_or("");
            format!(
                "{}:{}:{}:{}:{}:{}:{}:{}:{}",
                m.name,
                m.arity,
                if m.is_abstract { '1' } else { '0' },
                if m.ret_float { '1' } else { '0' },
                rc,
                pl.join(";"),
                escape_type_text(&m.ret_ty),
                if m.takes_any { '1' } else { '0' },
                escape_type_text(
                    &mimoid_lang_common::types::Ty::arrows(
                        m.param_types.clone(),
                        mimoid_lang_common::types::Ty::con("Unit"),
                    )
                    .encode()
                )
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_methods(s: &str) -> Vec<ClassMethodMeta> {
    s.split(',')
        .filter(|m| !m.is_empty())
        .filter_map(|m| {
            let sp: Vec<&str> = m.split(':').collect();
            if sp.len() < 6 {
                return None;
            }
            let param_lists = sp[5]
                .split(';')
                .filter(|x| !x.is_empty())
                .filter_map(|x| x.parse().ok())
                .collect();
            let mut param_types = Vec::new();
            if let Some(mut ty) = sp
                .get(8)
                .and_then(|s| mimoid_lang_common::types::Ty::decode(&unescape_type_text(s)))
            {
                while let mimoid_lang_common::types::Ty::Pi { dom, cod, .. } = ty {
                    param_types.push(*dom);
                    ty = *cod;
                }
            }
            Some(ClassMethodMeta {
                name: sp[0].to_owned(),
                arity: sp[1].parse().ok()?,
                is_abstract: sp[2] == "1",
                ret_float: sp[3] == "1",
                ret_class: (!sp[4].is_empty()).then(|| sp[4].to_owned()),
                param_lists,
                param_types,
                ret_ty: sp.get(6).map(|t| unescape_type_text(t)).unwrap_or_default(),
                takes_any: sp.get(7) == Some(&"1"),
            })
        })
        .collect()
}

pub fn env_class_metas(env: &NameEnv) -> BTreeMap<String, ScalaClassMeta> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            let key = n.name.strip_prefix(CLASS_META_PREFIX)?;
            let meta = ScalaClassMeta::decode(&n.symbol)?;
            Some((key.to_owned(), meta))
        })
        .collect()
}

pub fn env_anon_members(env: &NameEnv) -> BTreeSet<String> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| n.name.strip_prefix(ANON_MEMBER_PREFIX).map(str::to_owned))
        .collect()
}

pub fn env_val_metas(env: &NameEnv) -> BTreeMap<String, (ScalaValKind, bool, bool, bool)> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            let sym = n.name.strip_prefix(VAL_META_PREFIX)?;
            let decoded = ScalaValKind::decode(&n.symbol)?;
            Some((sym.to_owned(), decoded))
        })
        .collect()
}

pub fn parent_constr_apps(node: &CstNode) -> Vec<(&CstNode, Vec<String>)> {
    // `new A(1) with B { … }` has its parents without a template.
    let parents = if node.kind == "NewBody" {
        Some(node)
    } else {
        node.child_rule("Template")
            .and_then(|t| t.child_rule("InheritClauses"))
            .and_then(|i| i.child_rule("ConstrApps"))
    };
    let Some(parents) = parents else {
        return Vec::new();
    };
    parents
        .child_rules("ConstrApp")
        .into_iter()
        .filter_map(|ca| {
            let st1 = ca.child_rule("SimpleType1")?;
            let raw = st1.collect_text();
            let base = raw.split('[').next().unwrap_or(&raw).trim();
            let parts: Vec<String> = base
                .split('.')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some((ca, parts))
            }
        })
        .collect()
}

/// Resolve a parent reference `parts` starting from `enclosing_mod` against `metas`.
pub fn resolve_parent_symbol(
    enclosing_mod: &ModulePath,
    parts: &[String],
    metas: &BTreeMap<String, ScalaClassMeta>,
) -> Option<String> {
    if parts.is_empty() {
        return None;
    }
    for anc in enclosing_mod.ancestors() {
        let mut full = anc.0.clone();
        full.extend(parts.iter().cloned());
        let cand = qualified_symbol(&ModulePath(full), "");
        let cand = cand.strip_suffix("__").unwrap_or(&cand);
        if metas.contains_key(cand) {
            return Some(cand.to_owned());
        }
    }
    let direct = ModulePath(parts.to_vec());
    let direct_sym = qualified_symbol(&direct, "");
    let direct_sym = direct_sym.strip_suffix("__").unwrap_or(&direct_sym);
    if metas.contains_key(direct_sym) {
        return Some(direct_sym.to_owned());
    }
    None
}

/// The class of a parent reference, which can be a standard exception without an import. A class
/// of another package with the same name may be the one that an import names.
pub fn resolve_parent(
    enclosing_mod: &ModulePath,
    parts: &[String],
    metas: &BTreeMap<String, ScalaClassMeta>,
) -> Option<String> {
    resolve_parent_symbol(enclosing_mod, parts, metas).or_else(|| {
        let class = library_exception(parts, metas)?;
        let imported = parts.len() == 1
            && metas
                .keys()
                .any(|k| *k != class && symbol_name(k) == parts[0]);
        (!imported).then_some(class)
    })
}

/// The exception of the embedded library with the name `parts`: `RuntimeException`, or
/// `java.lang.RuntimeException`.
pub fn library_exception(
    parts: &[String],
    metas: &BTreeMap<String, ScalaClassMeta>,
) -> Option<String> {
    let (name, package) = parts.split_last()?;
    let class = qualified_symbol(&ModulePath::from_dotted("scala"), name);
    let named = package.is_empty() || package.join(".") == jvm_package(name);
    (named && is_throwable(&class, metas)).then_some(class)
}

/// The package of a class of the embedded library that is an exception in Scala.
pub fn jvm_package(name: &str) -> &'static str {
    match name {
        "NoSuchElementException" => "java.util",
        "IOException" | "FileNotFoundException" => "java.io",
        "ClosedByInterruptException" => "java.nio.channels",
        "MatchError" | "NotImplementedError" => "scala",
        _ => "java.lang",
    }
}

/// Whether the values of a class are exceptions.
pub fn is_throwable(sym: &str, metas: &BTreeMap<String, ScalaClassMeta>) -> bool {
    linearized_ancestors(sym, metas)
        .iter()
        .any(|c| c == "scala__Throwable" && metas.contains_key(c))
}

/// Resolve `parts` as a direct nested class/trait inside `owner_meta`.
pub fn exact_nested_class(
    owner_meta: &ScalaClassMeta,
    parts: &[String],
    metas: &BTreeMap<String, ScalaClassMeta>,
) -> Option<String> {
    let owner_name = symbol_name(
        owner_meta
            .symbol
            .strip_suffix(OBJ_META_SUFFIX)
            .unwrap_or(&owner_meta.symbol),
    );
    let mut full = owner_meta.module_path.child(&owner_name).0;
    full.extend(parts.iter().cloned());
    let cand = qualified_symbol(&ModulePath(full), "");
    let cand = cand.strip_suffix("__").unwrap_or(&cand);
    metas.contains_key(cand).then(|| cand.to_owned())
}

fn resolve_parent_in_outer(
    meta: &ScalaClassMeta,
    parts: &[String],
    metas: &BTreeMap<String, ScalaClassMeta>,
    visiting: &mut BTreeSet<String>,
) -> Option<String> {
    let mut outer_opt = meta.outer_class.clone();
    while let Some(outer_sym) = outer_opt {
        if !visiting.contains(&outer_sym) {
            let outer_lin = linearize_class(&outer_sym, metas, visiting);
            for anc_sym in outer_lin {
                if let Some(anc_meta) = metas.get(&anc_sym)
                    && let Some(hit) = exact_nested_class(anc_meta, parts, metas)
                {
                    return Some(hit);
                }
            }
        }
        outer_opt = metas.get(&outer_sym).and_then(|m| m.outer_class.clone());
    }
    None
}

/// Scala class/trait linearization (C3 right-to-left precedence, most specific first).
pub fn linearize_class(
    sym: &str,
    metas: &BTreeMap<String, ScalaClassMeta>,
    visiting: &mut BTreeSet<String>,
) -> Vec<String> {
    let Some(meta) = metas.get(sym) else {
        return vec![sym.to_owned()];
    };
    if !visiting.insert(sym.to_owned()) {
        return vec![sym.to_owned()];
    }
    let parent_syms: Vec<String> = meta
        .parent_refs
        .iter()
        .filter_map(|parts| {
            resolve_parent_in_outer(meta, parts, metas, visiting)
                .or_else(|| resolve_parent(&meta.module_path, parts, metas))
        })
        .collect();
    let mut acc: Vec<String> = Vec::new();
    for (idx, psym) in parent_syms.iter().enumerate() {
        let plin = linearize_class(psym, metas, visiting);
        if idx == 0 {
            acc = plin;
        } else {
            for item in plin.into_iter().rev() {
                if !acc.contains(&item) {
                    acc.insert(0, item);
                }
            }
        }
    }
    visiting.remove(sym);
    if !acc.contains(&sym.to_owned()) {
        acc.insert(0, sym.to_owned());
    }
    acc
}

pub fn linearized_ancestors(sym: &str, metas: &BTreeMap<String, ScalaClassMeta>) -> Vec<String> {
    let key = if metas.contains_key(sym) {
        sym.to_owned()
    } else if metas.contains_key(&obj_meta_key(sym)) {
        obj_meta_key(sym)
    } else {
        sym.to_owned()
    };
    let mut visiting = BTreeSet::new();
    linearize_class(&key, metas, &mut visiting)
}

pub fn field_cell_name(owner_sym: &str, field: &str) -> String {
    format!("_cell_{}_{}", clean_sym(owner_sym), clean_sym(field))
}

pub fn vt_key_field_get(owner_sym: &str, field: &str) -> u32 {
    ctor_hash(&format!("__get__{owner_sym}__{field}"))
}

pub fn vt_key_field_set(owner_sym: &str, field: &str) -> u32 {
    ctor_hash(&format!("__set__{owner_sym}__{field}"))
}

pub fn vt_key_method(method: &str) -> u32 {
    ctor_hash(&format!("__m__{method}"))
}

pub fn vt_key_setter(field: &str) -> u32 {
    ctor_hash(&format!("__m__{field}_="))
}

pub fn vt_key_super(class_sym: &str, method: &str) -> u32 {
    ctor_hash(&format!("__super__{class_sym}__{method}"))
}

/// The method of every instance that tells whether its class is, or extends, the class with the
/// hash given as the argument.
pub const VT_IS: u32 = 1;
/// The method of every exception that gives its text in the message of a program that it ends.
pub const VT_UNCAUGHT: u32 = 2;
/// The method of every instance that gives the name of its class on the Java virtual machine.
pub const VT_CLASS: u32 = 3;

pub fn vt_call(
    inst: FrontendExpr,
    key: u32,
    args: Vec<FrontendExpr>,
    extra_alts: Vec<mimoid::frontend_ir::FrontendAlt>,
    fresh: &mut mimoid_lang_common::ir::Fresh,
) -> FrontendExpr {
    // Only a mistake of the lowering gives another value here.
    let stop = FrontendExpr::BuiltinCall {
        name: UNSUPPORTED_BUILTIN.to_owned(),
        args: Vec::new(),
    };
    vt_call_or(inst, key, args, extra_alts, stop, fresh)
}

/// [`vt_call`] with `default` for a value that is neither an instance nor in `extra_alts`.
pub fn vt_call_or(
    inst: FrontendExpr,
    key: u32,
    args: Vec<FrontendExpr>,
    extra_alts: Vec<mimoid::frontend_ir::FrontendAlt>,
    default: FrontendExpr,
    fresh: &mut mimoid_lang_common::ir::Fresh,
) -> FrontendExpr {
    let iv = fresh.fresh("_inst");
    let vtv = fresh.fresh("_vt");
    let tagv = fresh.fresh("_itag");
    let mv = fresh.fresh("_meth");
    let mut call_args = Vec::with_capacity(1 + args.len());
    call_args.push(var(&iv));
    call_args.extend(args);
    let mut alts = vec![mimoid::frontend_ir::FrontendAlt {
        tag: TAG_INST,
        ctor_name: "_Inst".to_owned(),
        bindings: vec![vtv.clone(), tagv],
        body: let_in(
            &mv,
            mimoid_lang_common::ir::call_closure(
                var(&vtv),
                vec![mimoid_lang_common::ir::int(key as i64)],
            ),
            mimoid_lang_common::ir::call_closure(var(&mv), call_args),
        ),
    }];
    alts.extend(extra_alts);
    let_in(&iv, inst, case_expr(var(&iv), alts, Some(default)))
}

/// Extract bound variable identifiers from a `Pattern2` (for `val (a, b) = e` etc.).
pub fn collect_pattern_vars(node: &CstNode, out: &mut Vec<String>) {
    if node.kind == "PatVar" {
        let t = node.collect_text();
        if t != "_" && !t.is_empty() {
            out.push(t);
        }
        return;
    }
    if node.kind == "SimplePattern1"
        && node.child_rule("Id").is_none()
        && let Some(sr) = node.child_rule("SimpleRef")
        && let Some(id) = sr.child_rule("Id")
    {
        let txt_owned = id.collect_text();
        let txt = txt_owned.trim();
        if txt != "Nil"
            && txt != "None"
            && !txt.is_empty()
            && !txt.starts_with(|c: char| c.is_ascii_uppercase())
        {
            out.push(txt.to_owned());
        }
        return;
    }
    if node.kind == "Pattern2"
        && node.has_token("@")
        && let Some(id) = node.child_rule("Id")
    {
        out.push(id.collect_text().trim().to_owned());
    }
    for ch in &node.children {
        if !ch.is_token {
            collect_pattern_vars(ch, out);
        }
    }
}

/// Top-level / object `val`, `var`, `lazy val`, and extended `object` singleton initializer info
/// passed to `compile_library` (`finish_program`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopValKind {
    Val,
    Var,
    LazyVal,
    ObjInst,
}

/// Post-compilation program hook for Scala 3 (`FRONTEND.compile_library`):
/// wires top-level and `object`-level `val`, `var`, `lazy val`, and `object extends` singletons
/// into `mimoid_entry` using `RefNew` cells and `TailResumptive` handlers (ADR 0070).
pub fn finish_program(
    _sources: &[mimoid_lang_common::cli::SourceText],
    _csts: &[CstNode],
    env: &NameEnv,
    mods: Vec<FrontendCoreModule>,
) -> Result<Vec<FrontendCoreModule>, String> {
    let mut mods = crate::stdlib::link_reachable_stdlib(env, mods)?;
    let mut refs = BTreeSet::new();
    for f in mods.iter().flat_map(|m| &m.funcs) {
        collect_expr_refs(&f.body, &mut refs);
    }
    if let Some(rt) = crate::runtime::module(&refs) {
        if let Some(first) = mods.first_mut() {
            for c in rt.ctors {
                if !first.ctors.iter().any(|existing| existing.name == c.name) {
                    first.ctors.push(c);
                }
            }
            first.funcs.extend(rt.funcs);
        } else {
            mods.push(rt);
        }
    }
    for m in &mut mods {
        register_used_host_effects(m);
    }
    let full_env = crate::stdlib::merge_env(env);
    let val_metas = env_val_metas(&full_env);
    let class_metas = env_class_metas(&full_env);
    let has_entry = mods
        .first()
        .is_some_and(|m| m.funcs.iter().any(|f| f.name == "mimoid_entry"));

    let mut top_vals: Vec<(String, TopValKind)> = Vec::new();
    let mut init_funcs: BTreeMap<String, FrontendExpr> = BTreeMap::new();
    for m in &mods {
        for f in &m.funcs {
            if let Some(base) = f.name.strip_suffix(VAL_INIT_SUFFIX) {
                init_funcs.insert(base.to_owned(), f.body.clone());
                let kind = if let Some((vk, _, _, _)) = val_metas.get(base) {
                    match vk {
                        ScalaValKind::Val => TopValKind::Val,
                        ScalaValKind::Var => TopValKind::Var,
                        ScalaValKind::LazyVal => TopValKind::LazyVal,
                    }
                } else if base.ends_with(OBJ_INST_SUFFIX)
                    || class_metas.contains_key(base.strip_suffix(OBJ_INST_SUFFIX).unwrap_or(""))
                {
                    TopValKind::ObjInst
                } else {
                    TopValKind::Val
                };
                top_vals.push((base.to_owned(), kind));
            }
        }
    }

    if !has_entry {
        return Ok(mods);
    }
    for f in mods.iter_mut().flat_map(|m| m.funcs.iter_mut()) {
        if f.name != "mimoid_entry" {
            f.is_pub = false;
        }
    }
    if top_vals.is_empty() {
        return Ok(mods);
    }

    // Topological sort among eager initializers (`Val`, `Var`, `ObjInst`) while keeping original order as tie-breaker.
    let mut eager: Vec<(String, TopValKind)> = Vec::new();
    let mut lazy: Vec<String> = Vec::new();
    for (sym, kind) in &top_vals {
        if *kind == TopValKind::LazyVal {
            lazy.push(sym.clone());
        } else {
            eager.push((sym.clone(), *kind));
        }
    }
    let ordered_eager = topo_sort_inits(&eager, &init_funcs);

    // Rewrite getters so reads go through the runtime handlers inside `mimoid_entry`.
    let kind_map: BTreeMap<String, TopValKind> = top_vals.iter().cloned().collect();
    for m in &mut mods {
        for f in &mut m.funcs {
            if let Some(&kind) = kind_map.get(&f.name) {
                f.body = match kind {
                    TopValKind::Val | TopValKind::Var | TopValKind::ObjInst => {
                        perform(None, format!("{}{VAL_GET_OP_SUFFIX}", f.name), Vec::new())
                    }
                    TopValKind::LazyVal => {
                        let vname = "_lv".to_owned();
                        let init_name = format!("{}{VAL_INIT_SUFFIX}", f.name);
                        let get_op = format!("{}{VAL_GET_OP_SUFFIX}", f.name);
                        let set_op = format!("{}{VAL_SET_OP_SUFFIX}", f.name);
                        case_expr(
                            perform(None, get_op, Vec::new()),
                            vec![
                                mimoid::frontend_ir::FrontendAlt {
                                    tag: TAG_SOME,
                                    ctor_name: "Some".to_owned(),
                                    bindings: vec![vname.clone()],
                                    body: var(&vname),
                                },
                                mimoid::frontend_ir::FrontendAlt {
                                    tag: TAG_NONE,
                                    ctor_name: "None".to_owned(),
                                    bindings: Vec::new(),
                                    body: let_in(
                                        &vname,
                                        app(init_name, Vec::new()),
                                        let_in(
                                            "_ls",
                                            perform(None, set_op, vec![var(&vname)]),
                                            var(&vname),
                                        ),
                                    ),
                                },
                            ],
                            None,
                        )
                    }
                };
            }
        }
    }

    if let Some(entry) = mods
        .first_mut()
        .and_then(|m| m.funcs.iter_mut().find(|f| f.name == "mimoid_entry"))
    {
        // An exception of an initializer is written like one of `main`.
        let start = match &mut entry.body {
            FrontendExpr::TryCatch { body, .. } => &mut **body,
            body => body,
        };
        let mut body = std::mem::replace(start, unit());

        // Initialize eager `val`, `var`, and `object extends` singletons in dependency order.
        for (k, (sym, _)) in ordered_eager.iter().enumerate().rev() {
            let cell_name = format!("_sval{k}");
            body = let_in(
                format!("_svalinit{k}"),
                prim(
                    PrimOp::RefSet,
                    vec![
                        var(&cell_name),
                        app(format!("{sym}{VAL_INIT_SUFFIX}"), Vec::new()),
                    ],
                ),
                body,
            );
        }
        *start = body;
        let mut body = std::mem::replace(&mut entry.body, unit());

        // Install `TailResumptive` handlers for lazy vals (`None`/`Some(v)` cells).
        let base_lazy = ordered_eager.len();
        for (k, sym) in lazy.iter().enumerate().rev() {
            let cell_name = format!("_sval{}", base_lazy + k);
            body = handle_expr(
                body,
                vec![
                    FrontendHandler {
                        op: format!("{sym}{VAL_GET_OP_SUFFIX}"),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: resume_expr(prim(PrimOp::RefGet, vec![var(&cell_name)])),
                    },
                    FrontendHandler {
                        op: format!("{sym}{VAL_SET_OP_SUFFIX}"),
                        effect_match: None,
                        params: vec!["_sv".to_owned()],
                        kind: HandlerKind::TailResumptive,
                        body: resume_expr(prim(
                            PrimOp::RefSet,
                            vec![
                                var(&cell_name),
                                make_con(TAG_SOME, "Some", vec![var("_sv")]),
                            ],
                        )),
                    },
                ],
                None,
            );
        }

        // Install `TailResumptive` handlers for eager `val`, `var`, and object singletons.
        for (k, (sym, kind)) in ordered_eager.iter().enumerate().rev() {
            let cell_name = format!("_sval{k}");
            let mut handlers = vec![FrontendHandler {
                op: format!("{sym}{VAL_GET_OP_SUFFIX}"),
                effect_match: None,
                params: Vec::new(),
                kind: HandlerKind::TailResumptive,
                body: resume_expr(prim(PrimOp::RefGet, vec![var(&cell_name)])),
            }];
            if *kind == TopValKind::Var {
                handlers.push(FrontendHandler {
                    op: format!("{sym}{VAL_SET_OP_SUFFIX}"),
                    effect_match: None,
                    params: vec!["_sv".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(prim(PrimOp::RefSet, vec![var(&cell_name), var("_sv")])),
                });
            }
            body = handle_expr(body, handlers, None);
        }

        // Allocate cells for lazy vals (`RefNew(None)`) and eager vals (`RefNew(unit())`).
        for k in (0..lazy.len()).rev() {
            let cell_name = format!("_sval{}", base_lazy + k);
            body = let_in(
                cell_name,
                prim(PrimOp::RefNew, vec![make_con(TAG_NONE, "None", Vec::new())]),
                body,
            );
        }
        for k in (0..ordered_eager.len()).rev() {
            let cell_name = format!("_sval{k}");
            body = let_in(cell_name, prim(PrimOp::RefNew, vec![unit()]), body);
        }
        entry.body = body;
    }

    retain_reachable(&mut mods);

    Ok(mods)
}

/// Remove the functions that `mimoid_entry` does not reach. The handlers of the values are only
/// around the entry, so a function that reads a value and is never called has no handler.
fn retain_reachable(mods: &mut [FrontendCoreModule]) {
    let bodies: BTreeMap<&str, &FrontendExpr> = mods
        .iter()
        .flat_map(|m| &m.funcs)
        .map(|f| (f.name.as_str(), &f.body))
        .collect();
    let mut reached = BTreeSet::new();
    let mut names = BTreeSet::from(["mimoid_entry".to_owned()]);
    while let Some(name) = names.pop_first() {
        if let Some(body) = bodies.get(name.as_str())
            && reached.insert(name)
        {
            collect_expr_refs(body, &mut names);
        }
    }
    for m in mods {
        m.funcs.retain(|f| reached.contains(&f.name));
    }
}

fn topo_sort_inits(
    eager: &[(String, TopValKind)],
    init_funcs: &BTreeMap<String, FrontendExpr>,
) -> Vec<(String, TopValKind)> {
    let idx_of: BTreeMap<String, usize> = eager
        .iter()
        .enumerate()
        .map(|(i, (s, _))| (s.clone(), i))
        .collect();
    let mut deps: Vec<Vec<usize>> = Vec::with_capacity(eager.len());
    for (sym, _) in eager {
        let mut refs = BTreeSet::new();
        if let Some(expr) = init_funcs.get(sym) {
            collect_expr_refs(expr, &mut refs);
        }
        let mut ds = Vec::new();
        for r in refs {
            let clean = r
                .strip_suffix(VAL_GET_OP_SUFFIX)
                .or_else(|| r.strip_suffix(VAL_SET_OP_SUFFIX))
                .unwrap_or(&r);
            if let Some(&di) = idx_of.get(clean)
                && di != idx_of[sym]
            {
                ds.push(di);
            }
        }
        deps.push(ds);
    }

    let mut state = vec![0u8; eager.len()]; // 0=unvisited, 1=visiting, 2=done
    let mut out = Vec::with_capacity(eager.len());
    fn visit(
        i: usize,
        deps: &[Vec<usize>],
        eager: &[(String, TopValKind)],
        state: &mut [u8],
        out: &mut Vec<(String, TopValKind)>,
    ) {
        if state[i] != 0 {
            return;
        }
        state[i] = 1;
        for &d in &deps[i] {
            visit(d, deps, eager, state, out);
        }
        state[i] = 2;
        out.push(eager[i].clone());
    }
    for i in 0..eager.len() {
        visit(i, &deps, eager, &mut state, &mut out);
    }
    out
}

fn collect_expr_refs(e: &FrontendExpr, out: &mut BTreeSet<String>) {
    match e {
        FrontendExpr::Var(s) => {
            out.insert(s.clone());
        }
        FrontendExpr::App { func, args, .. } => {
            out.insert(func.clone());
            args.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::Closure { func, captures } => {
            out.insert(func.clone());
            captures.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::HostCall { eff, op, args } => {
            if eff.is_none() {
                out.insert(format!("%host:{op}"));
            }
            args.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::Perform { op, args, .. } => {
            out.insert(op.clone());
            args.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::Force(body)
        | FrontendExpr::Resume(body)
        | FrontendExpr::Throw(body)
        | FrontendExpr::Assume { body, .. } => collect_expr_refs(body, out),
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            collect_expr_refs(value, out);
            collect_expr_refs(body, out);
        }
        FrontendExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_expr_refs(&b.value, out);
            }
            collect_expr_refs(body, out);
        }
        FrontendExpr::Join { body, cont, .. } => {
            collect_expr_refs(body, out);
            collect_expr_refs(cont, out);
        }
        FrontendExpr::Jump { args, .. }
        | FrontendExpr::Prim { args, .. }
        | FrontendExpr::MakeCon { fields: args, .. }
        | FrontendExpr::BuiltinCall { args, .. } => {
            args.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            collect_expr_refs(closure, out);
            args.iter().for_each(|a| collect_expr_refs(a, out));
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_expr_refs(cond, out);
            collect_expr_refs(then_br, out);
            collect_expr_refs(else_br, out);
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_expr_refs(scrutinee, out);
            for a in alts {
                collect_expr_refs(&a.body, out);
            }
            if let Some(d) = default {
                collect_expr_refs(d, out);
            }
        }
        FrontendExpr::While { cond, body } => {
            collect_expr_refs(cond, out);
            collect_expr_refs(body, out);
        }
        FrontendExpr::TryCatch { body, handler, .. } => {
            collect_expr_refs(body, out);
            collect_expr_refs(handler, out);
        }
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            collect_expr_refs(body, out);
            for h in handlers {
                collect_expr_refs(&h.body, out);
            }
            if let Some((_, rb)) = ret {
                collect_expr_refs(rb, out);
            }
        }
        FrontendExpr::RecordMake { fields } => {
            for (_, v) in fields {
                collect_expr_refs(v, out);
            }
        }
        FrontendExpr::RecordGet { record, .. } => collect_expr_refs(record, out),
        FrontendExpr::RecordSet { record, value, .. } => {
            collect_expr_refs(record, out);
            collect_expr_refs(value, out);
        }
        FrontendExpr::IntLit(_)
        | FrontendExpr::FloatLit(_)
        | FrontendExpr::BoolLit(_)
        | FrontendExpr::StrLit(_)
        | FrontendExpr::HostOpaqueLit { .. }
        | FrontendExpr::BigIntLit { .. }
        | FrontendExpr::Erased
        | FrontendExpr::MakeEffectWitness { .. }
        | FrontendExpr::UnitLit => {}
    }
}

/// Adds `rt_*` host effect declarations for every `HostCall` referenced by `module`.
pub fn register_used_host_effects(module: &mut FrontendCoreModule) {
    let mut refs = BTreeSet::new();
    for f in &module.funcs {
        collect_expr_refs(&f.body, &mut refs);
    }
    let has = |effects: &[mimoid::frontend_ir::FrontendHostEffect], op: &str| {
        effects.iter().any(|h| h.op == op)
    };
    const P: FrontendValType = FrontendValType::HeapPtr;
    const I: FrontendValType = FrontendValType::Scalar;
    for r in refs {
        let Some(op) = r.strip_prefix("%host:") else {
            continue;
        };
        if has(&module.host_effects, op) {
            continue;
        }
        let effect = match op {
            "rt_putstr" => rt_putstr_host_effect(),
            "rt_hput_bytes" => rt_host_effect(op, &[I, P, I]),
            "rt_monotonic_now" | "rt_realtime_now" => rt_host_effect(op, &[]),
            "rt_thread_delay" => rt_host_effect(op, &[I]),
            "rt_does_file_exist" | "rt_file_size" => rt_host_effect(op, &[P]),
            "rt_read_file_into" | "rt_env_into" | "rt_realpath_into" => {
                rt_host_effect(op, &[P, P, I])
            }
            "rt_arg_into" => rt_host_effect(op, &[I, P, I]),
            "rt_cwd_into" | "rt_home_into" => rt_host_effect(op, &[P, I]),
            _ => continue,
        };
        module.host_effects.push(effect);
    }
}
