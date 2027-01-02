//! Bidirectional type parsing, unification, `given`/`using`/`implicit` search,
//! `extension`/`implicit class` resolution, placeholder `_`, and SAM conversion (ADR 0071).

pub(crate) mod decls;
pub(crate) mod infer;

use mimoid_lang_common::names::{ExportedName, ModulePath, NameEnv, NameKind, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Quantity, Subst, Ty, unify};
use std::collections::{BTreeMap, BTreeSet};

pub const GIVEN_META_PREFIX: &str = "%given:";
pub const EXT_META_PREFIX: &str = "%ext:";
pub const SIG_META_PREFIX: &str = "%sig:";

/// The separator in the hidden names of the interfaces. A type can have `|` in its name.
const SEP: char = '\u{1f}';

const MAX_IMPLICIT_DEPTH: usize = 16;

#[derive(Debug, Clone)]
pub struct ImplicitCandidate {
    pub symbol: String,
    pub module_path: ModulePath,
    pub name: String,
    pub is_given: bool,
    pub is_val: bool,
    pub type_params: Vec<String>,
    pub context: Vec<Ty>,
    pub result_ty: Ty,
}

impl ImplicitCandidate {
    pub fn to_exported(&self) -> ExportedName {
        ExportedName {
            name: format!("{GIVEN_META_PREFIX}{}", self.symbol),
            symbol: self.encode(),
            kind: NameKind::Value,
            public: true,
        }
    }

    fn encode(&self) -> String {
        let tps = self.type_params.join(",");
        let ctx: Vec<String> = self.context.iter().map(Ty::encode).collect();
        format!(
            "{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}",
            self.symbol,
            self.module_path.0.join("."),
            self.name,
            if self.is_given { '1' } else { '0' },
            if self.is_val { '1' } else { '0' },
            tps,
            ctx.join(","),
            self.result_ty.encode()
        )
    }

    pub fn decode(s: &str) -> Option<Self> {
        let p: Vec<&str> = s.split(SEP).collect();
        if p.len() < 8 {
            return None;
        }
        let type_params = p[5]
            .split(',')
            .filter(|x| !x.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        let context = p[6]
            .split(',')
            .filter(|x| !x.is_empty())
            .map(Ty::decode)
            .collect::<Option<Vec<_>>>()?;
        let result_ty = Ty::decode(p[7])?;
        Some(Self {
            symbol: p[0].to_owned(),
            module_path: ModulePath::from_dotted(p[1]),
            name: p[2].to_owned(),
            is_given: p[3] == "1",
            is_val: p[4] == "1",
            type_params,
            context,
            result_ty,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ExtensionCandidate {
    pub method_name: String,
    pub target_symbol: String,
    pub module_path: ModulePath,
    pub type_params: Vec<String>,
    pub receiver_ty: Ty,
    pub leading_implicits: Vec<Ty>,
    pub trailing_implicits: Vec<Ty>,
    pub value_params: Vec<Ty>,
    pub return_ty: Ty,
    pub via_wrapper_ctor: Option<String>,
}

impl ExtensionCandidate {
    pub fn to_exported(&self, unique_tag: &str) -> ExportedName {
        ExportedName {
            name: format!("{EXT_META_PREFIX}{unique_tag}"),
            symbol: self.encode(),
            kind: NameKind::Value,
            public: true,
        }
    }

    fn encode(&self) -> String {
        let lead: Vec<String> = self.leading_implicits.iter().map(Ty::encode).collect();
        let trail: Vec<String> = self.trailing_implicits.iter().map(Ty::encode).collect();
        let vals: Vec<String> = self.value_params.iter().map(Ty::encode).collect();
        format!(
            "{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}",
            self.method_name,
            self.target_symbol,
            self.module_path.0.join("."),
            self.type_params.join(","),
            self.receiver_ty.encode(),
            lead.join(","),
            trail.join(","),
            vals.join(","),
            self.return_ty.encode(),
            self.via_wrapper_ctor.as_deref().unwrap_or("")
        )
    }

    pub fn decode(s: &str) -> Option<Self> {
        let p: Vec<&str> = s.split(SEP).collect();
        if p.len() < 10 {
            return None;
        }
        let decode_list = |txt: &str| -> Option<Vec<Ty>> {
            txt.split(',')
                .filter(|x| !x.is_empty())
                .map(Ty::decode)
                .collect()
        };
        Some(Self {
            method_name: p[0].to_owned(),
            target_symbol: p[1].to_owned(),
            module_path: ModulePath::from_dotted(p[2]),
            type_params: p[3]
                .split(',')
                .filter(|x| !x.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
            receiver_ty: Ty::decode(p[4])?,
            leading_implicits: decode_list(p[5])?,
            trailing_implicits: decode_list(p[6])?,
            value_params: decode_list(p[7])?,
            return_ty: Ty::decode(p[8])?,
            via_wrapper_ctor: (!p[9].is_empty()).then(|| p[9].to_owned()),
        })
    }
}

#[derive(Debug, Clone)]
pub struct DefSigMeta {
    pub symbol: String,
    pub type_params: Vec<String>,
    pub explicit_params: Vec<Ty>,
    pub implicit_params: Vec<Ty>,
    pub return_ty: Ty,
}

impl DefSigMeta {
    pub fn to_exported(&self) -> ExportedName {
        ExportedName {
            name: format!("{SIG_META_PREFIX}{}", self.symbol),
            symbol: self.encode(),
            kind: NameKind::Value,
            public: false,
        }
    }

    fn encode(&self) -> String {
        let ep: Vec<String> = self.explicit_params.iter().map(Ty::encode).collect();
        let ip: Vec<String> = self.implicit_params.iter().map(Ty::encode).collect();
        format!(
            "{}{SEP}{}{SEP}{}{SEP}{}{SEP}{}",
            self.symbol,
            self.type_params.join(","),
            ep.join(","),
            ip.join(","),
            self.return_ty.encode()
        )
    }

    pub fn decode(s: &str) -> Option<Self> {
        let p: Vec<&str> = s.split(SEP).collect();
        if p.len() < 5 {
            return None;
        }
        let decode_list = |txt: &str| -> Option<Vec<Ty>> {
            txt.split(',')
                .filter(|x| !x.is_empty())
                .map(Ty::decode)
                .collect()
        };
        Some(Self {
            symbol: p[0].to_owned(),
            type_params: p[1]
                .split(',')
                .filter(|x| !x.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
            explicit_params: decode_list(p[2])?,
            implicit_params: decode_list(p[3])?,
            return_ty: Ty::decode(p[4])?,
        })
    }
}

pub fn env_given_candidates(env: &NameEnv) -> Vec<ImplicitCandidate> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            n.name.strip_prefix(GIVEN_META_PREFIX)?;
            ImplicitCandidate::decode(&n.symbol)
        })
        .collect()
}

pub fn env_ext_candidates(env: &NameEnv) -> Vec<ExtensionCandidate> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            n.name.strip_prefix(EXT_META_PREFIX)?;
            ExtensionCandidate::decode(&n.symbol)
        })
        .collect()
}

pub fn env_def_sigs(env: &NameEnv) -> BTreeMap<String, DefSigMeta> {
    env.modules
        .values()
        .flat_map(|m| m.names.iter())
        .filter_map(|n| {
            n.name.strip_prefix(SIG_META_PREFIX)?;
            let sig = DefSigMeta::decode(&n.symbol)?;
            Some((sig.symbol.clone(), sig))
        })
        .collect()
}

pub fn fn_ty(params: Vec<Ty>, ret: Ty) -> Ty {
    params.into_iter().rev().fold(ret, |cod, dom| Ty::Pi {
        name: None,
        implicit: false,
        quantity: Quantity::Many,
        dom: Box::new(dom),
        cod: Box::new(cod),
    })
}

pub fn normalize_con_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed {
        "scala.util.NotGiven" | "NotGiven" => "NotGiven".to_owned(),
        "scala.math.Ordering" | "Ordering" => "Ordering".to_owned(),
        "scala.Predef.=:=" | "=:=" => "=:=".to_owned(),
        "java.util.Set" | "scala.runtime.JSet" => "JSet".to_owned(),
        "java.util.List" | "scala.runtime.JList" => "JList".to_owned(),
        "java.util.Iterator" | "scala.runtime.JIterator" => "JIterator".to_owned(),
        "java.lang.Iterable" | "scala.runtime.JIterable" => "JIterable".to_owned(),
        "java.util.Enumeration" | "scala.runtime.JEnumeration" => "JEnumeration".to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// Extract type parameter names and context-bound constraints `[A: Ord]` from
/// `DefTypeParamClause` or `ClsTypeParamClause`.
pub fn extract_type_params_and_bounds(clause_node: &CstNode) -> (Vec<String>, Vec<(String, Ty)>) {
    let mut tparams = Vec::new();
    let mut bounds = Vec::new();
    for tp in clause_node
        .find_all("DefTypeParam")
        .into_iter()
        .chain(clause_node.find_all("ClsTypeParam"))
    {
        if let Some(id) = tp.find_all("Id").into_iter().next() {
            let name = id.collect_text().trim().to_owned();
            tparams.push(name);
        }
    }
    let tp_set: BTreeSet<String> = tparams.iter().cloned().collect();
    for tp in clause_node
        .find_all("DefTypeParam")
        .into_iter()
        .chain(clause_node.find_all("ClsTypeParam"))
    {
        let Some(id) = tp.find_all("Id").into_iter().next() else {
            continue;
        };
        let tp_name = id.collect_text().trim().to_owned();
        if let Some(tacb) = tp.child_rule("TypeAndCtxBounds")
            && let Some(cbs) = tacb.child_rule("ContextBounds")
        {
            for cb in cbs.child_rules("ContextBound") {
                if let Some(ty_n) = cb.child_rule("Type") {
                    let tc_ty = parse_scala_type(ty_n, &tp_set);
                    let full_ty = Ty::app(tc_ty, Ty::Var(tp_name.clone()));
                    let ev_name = cb
                        .child_rule("Id")
                        .map(|n| n.collect_text().trim().to_owned())
                        .unwrap_or_else(|| format!("_ev_{tp_name}_{}", bounds.len()));
                    bounds.push((ev_name, full_ty));
                }
            }
        }
    }
    (tparams, bounds)
}

/// Parse a Scala 3 `Type`, `SimpleType1`, `AnnotType`, or `GivenType` CST node into `Ty`.
pub fn parse_scala_type(node: &CstNode, type_vars: &BTreeSet<String>) -> Ty {
    match node.kind.as_str() {
        "Type" => {
            if let Some(ft) = node.child_rule("FunType") {
                return parse_fun_type(ft, type_vars);
            }
            if let Some(it) = node.child_rule("InfixType") {
                return parse_infix_type(it, type_vars);
            }
            if let Some(sub) = node.child_rule("Type") {
                return parse_scala_type(sub, type_vars);
            }
        }
        "FunType" => return parse_fun_type(node, type_vars),
        "InfixType" => return parse_infix_type(node, type_vars),
        "RefinedType" | "AnnotType" | "SimpleType" | "GivenType" => {
            if let Some(st1) = node.child_rule("SimpleType1") {
                return parse_simple_type1(st1, type_vars);
            }
            if let Some(at) = node.child_rule("AnnotType") {
                return parse_scala_type(at, type_vars);
            }
            if let Some(st) = node.child_rule("SimpleType") {
                return parse_scala_type(st, type_vars);
            }
        }
        "SimpleType1" => return parse_simple_type1(node, type_vars),
        "ParamType" => {
            if let Some(pvt) = node.child_rule("ParamValueType")
                && let Some(t) = pvt.child_rule("Type")
            {
                return parse_scala_type(t, type_vars);
            }
        }
        _ => {}
    }
    parse_type_text(&node.collect_text(), type_vars)
}

fn parse_fun_type(ft: &CstNode, type_vars: &BTreeSet<String>) -> Ty {
    let mut doms = Vec::new();
    if let Some(fta) = ft.child_rule("FunTypeArgs") {
        if let Some(it) = fta.child_rule("InfixType") {
            doms.push(parse_infix_type(it, type_vars));
        } else if let Some(fat) = fta.child_rule("FunArgTypes") {
            for item in fat.child_rules("FunArgType") {
                if let Some(t) = item.child_rule("Type") {
                    doms.push(parse_scala_type(t, type_vars));
                }
            }
        } else if let Some(fpc) = fta.child_rule("FunParamClause") {
            for tfp in fpc.child_rules("TypedFunParam") {
                if let Some(t) = tfp.child_rule("Type") {
                    doms.push(parse_scala_type(t, type_vars));
                }
            }
        }
    }
    let cod = ft
        .child_rule("Type")
        .map(|t| parse_scala_type(t, type_vars))
        .unwrap_or(Ty::Undetermined);
    fn_ty(doms, cod)
}

fn parse_infix_type(it: &CstNode, type_vars: &BTreeSet<String>) -> Ty {
    let Some(first) = it.child_rule("RefinedType") else {
        return Ty::Undetermined;
    };
    let mut cur = parse_scala_type(first, type_vars);
    for tail in it.child_rules("InfixTypeTail") {
        let Some(rhs_n) = tail.child_rule("RefinedType") else {
            continue;
        };
        let rhs = parse_scala_type(rhs_n, type_vars);
        let op = tail
            .child_rule("TypeOp")
            .map(|o| normalize_con_name(&o.collect_text()))
            .unwrap_or_else(|| "with".to_owned());
        cur = Ty::app(Ty::app(Ty::Con(op), cur), rhs);
    }
    cur
}

fn parse_simple_type1(st1: &CstNode, type_vars: &BTreeSet<String>) -> Ty {
    let Some(head) = st1.child_rule("SimpleTypeHead") else {
        return Ty::Undetermined;
    };
    let mut cur = if let Some(ts) = head.child_rule("Types") {
        let items: Vec<Ty> = ts
            .child_rules("Type")
            .into_iter()
            .map(|t| parse_scala_type(t, type_vars))
            .collect();
        match items.len() {
            0 => Ty::Con("Unit".to_owned()),
            1 => items.into_iter().next().unwrap(),
            n => {
                let mut t = Ty::Con(format!("_Tuple{n}"));
                for arg in items {
                    t = Ty::app(t, arg);
                }
                t
            }
        }
    } else {
        let txt = head.collect_text();
        let trimmed = txt.trim();
        let short = trimmed.rsplit('.').next().unwrap_or(trimmed).trim();
        if type_vars.contains(short) && !trimmed.contains('.') {
            Ty::Var(short.to_owned())
        } else {
            Ty::Con(normalize_con_name(trimmed))
        }
    };
    for tail in st1.child_rules("SimpleTypeTail") {
        if let Some(ta) = tail.child_rule("TypeArgs") {
            for arg_n in ta.child_rules("TypeArg") {
                let arg_ty = arg_n
                    .child_rule("Type")
                    .map(|t| parse_scala_type(t, type_vars))
                    .unwrap_or(Ty::Undetermined);
                cur = Ty::app(cur, arg_ty);
            }
        } else if let Some(id_n) = tail.child_rule("Id") {
            let member = id_n.collect_text().trim().to_owned();
            if let Ty::Con(ref c) = cur {
                cur = Ty::Con(normalize_con_name(&format!("{c}.{member}")));
            }
        }
    }
    cur
}

pub fn parse_type_text(txt: &str, type_vars: &BTreeSet<String>) -> Ty {
    let t = txt.trim();
    if t.is_empty() {
        return Ty::Undetermined;
    }
    if let Some(inner) = t.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
        && split_top_level_commas(inner).len() >= 2
        && !t.contains("=>")
    {
        let parts = split_top_level_commas(inner);
        let mut cur = Ty::Con(format!("_Tuple{}", parts.len()));
        for part in parts {
            cur = Ty::app(cur, parse_type_text(part, type_vars));
        }
        return cur;
    }
    if let Some((head_raw, args_raw)) = t.split_once('[')
        && let Some(inner) = args_raw.strip_suffix(']')
    {
        let head = parse_type_text(head_raw, type_vars);
        let mut cur = head;
        for part in split_top_level_commas(inner) {
            cur = Ty::app(cur, parse_type_text(part, type_vars));
        }
        return cur;
    }
    let short = t.rsplit('.').next().unwrap_or(t).trim();
    if type_vars.contains(short) && !t.contains('.') {
        Ty::Var(short.to_owned())
    } else {
        Ty::Con(normalize_con_name(t))
    }
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Replace `Ty::Var(v)` with fresh `Ty::Meta`s for all `v` in `type_params`.
pub fn instantiate_ty(ty: &Ty, mapping: &BTreeMap<String, Ty>) -> Ty {
    match ty {
        Ty::Var(v) => mapping
            .get(v)
            .cloned()
            .unwrap_or_else(|| Ty::Var(v.clone())),
        Ty::App(f, a) => Ty::app(instantiate_ty(f, mapping), instantiate_ty(a, mapping)),
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(instantiate_ty(dom, mapping)),
            cod: Box::new(instantiate_ty(cod, mapping)),
        },
        other => other.clone(),
    }
}

pub fn fresh_var_map(type_params: &[String], subst: &mut Subst) -> BTreeMap<String, Ty> {
    type_params
        .iter()
        .map(|tp| (tp.clone(), subst.fresh()))
        .collect()
}

pub fn ty_head_con(ty: &Ty) -> Option<&str> {
    let (h, _) = ty.spine();
    match h {
        Ty::Con(c) => Some(c.as_str()),
        _ => None,
    }
}

pub fn ty_con_names(ty: &Ty, out: &mut BTreeSet<String>) {
    match ty {
        Ty::Con(c) => {
            out.insert(c.clone());
            if let Some(short) = c.rsplit('.').next() {
                out.insert(short.to_owned());
            }
        }
        Ty::App(f, a) => {
            ty_con_names(f, out);
            ty_con_names(a, out);
        }
        Ty::Pi { dom, cod, .. } => {
            ty_con_names(dom, out);
            ty_con_names(cod, out);
        }
        _ => {}
    }
}

/// Specificity rank: concrete head/args rank higher than polymorphic `Var` patterns.
fn specificity_score(ty: &Ty) -> usize {
    match ty {
        Ty::Con(_) => 4,
        Ty::App(f, a) => specificity_score(f) + specificity_score(a),
        Ty::Pi { dom, cod, .. } => 2 + specificity_score(dom) + specificity_score(cod),
        Ty::Var(_) => 1,
        _ => 0,
    }
}

/// Resolution result for a single implicit argument synthesis.
#[derive(Debug, Clone)]
pub enum ResolvedDict {
    LocalVar(String),
    Call {
        symbol: String,
        is_val: bool,
        /// The type arguments of the `given`.
        types: BTreeMap<String, Ty>,
        args: Vec<ResolvedDict>,
    },
    NotGivenDummy,
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_implicit(
    target_ty: &Ty,
    local_implicits: &[(String, Ty)],
    current_scopes: &[ModulePath],
    imported_modules: &[ModulePath],
    candidates: &[ImplicitCandidate],
    env: &NameEnv,
    node: &CstNode,
    depth: usize,
) -> Result<ResolvedDict, String> {
    // Handle `NotGiven[T]` (ADR 0071 I7): succeeds iff resolving `T` finds no instance.
    let (head, args) = target_ty.spine();
    if matches!(head, Ty::Con(c) if c == "NotGiven") && args.len() == 1 {
        let inner = args[0];
        return match resolve_implicit(
            inner,
            local_implicits,
            current_scopes,
            imported_modules,
            candidates,
            env,
            node,
            depth + 1,
        ) {
            Ok(_) => Err(format!(
                "{}:{}: no implicit instance for `{target_ty}`",
                node.span.start.line, node.span.start.column
            )),
            Err(_) => Ok(ResolvedDict::NotGivenDummy),
        };
    }

    if depth > MAX_IMPLICIT_DEPTH {
        return Err(format!(
            "{}:{}: no implicit instance for `{target_ty}`",
            node.span.start.line, node.span.start.column
        ));
    }

    // Tier 1: local scope (`using` / `implicit` params and local `given`/`implicit val`)
    let mut local_hits: Vec<(usize, ResolvedDict, String)> = Vec::new();
    for (vname, lty) in local_implicits.iter().rev() {
        let mut s = Subst::new();
        if unify(&mut s, lty, target_ty).is_ok() {
            local_hits.push((
                specificity_score(lty),
                ResolvedDict::LocalVar(vname.clone()),
                vname.clone(),
            ));
        }
    }
    if let Some(res) = pick_unique_tier(local_hits, target_ty, node)? {
        return Ok(res);
    }

    // Group non-local candidates by Scala 3 priority tiers:
    // Tier 2: current enclosing scopes (innermost scope beats outer scope)
    // Tier 3: imported modules
    // Tier 4: companion objects of type constructors mentioned in `target_ty`
    let mut con_names = BTreeSet::new();
    ty_con_names(target_ty, &mut con_names);

    let mut companion_paths: BTreeSet<ModulePath> = BTreeSet::new();
    for cname in &con_names {
        let cp = ModulePath::from_dotted(cname);
        if env.has_module(&cp) {
            companion_paths.insert(cp);
        }
        for sc in current_scopes {
            let nested = sc.child(cname);
            if env.has_module(&nested) {
                companion_paths.insert(nested);
            }
        }
        for imp_m in imported_modules {
            let nested = imp_m.child(cname);
            if env.has_module(&nested) {
                companion_paths.insert(nested);
            }
        }
    }

    let mut tier_lists: Vec<Vec<&ImplicitCandidate>> = Vec::new();
    for sc in current_scopes.iter().rev() {
        let hits: Vec<&ImplicitCandidate> =
            candidates.iter().filter(|c| &c.module_path == sc).collect();
        if !hits.is_empty() {
            tier_lists.push(hits);
        }
    }
    let imp_hits: Vec<&ImplicitCandidate> = candidates
        .iter()
        .filter(|c| imported_modules.contains(&c.module_path))
        .collect();
    if !imp_hits.is_empty() {
        tier_lists.push(imp_hits);
    }
    let comp_hits: Vec<&ImplicitCandidate> = candidates
        .iter()
        .filter(|c| companion_paths.contains(&c.module_path))
        .collect();
    if !comp_hits.is_empty() {
        tier_lists.push(comp_hits);
    }
    // Fallback root / same-file visible candidates not yet covered
    let rem_hits: Vec<&ImplicitCandidate> = candidates
        .iter()
        .filter(|c| c.module_path.0.is_empty() && !current_scopes.contains(&c.module_path))
        .collect();
    if !rem_hits.is_empty() {
        tier_lists.push(rem_hits);
    }

    for tier in tier_lists {
        let mut tier_hits: Vec<(usize, ResolvedDict, String)> = Vec::new();
        for cand in tier {
            let mut s = Subst::new();
            let vmap = fresh_var_map(&cand.type_params, &mut s);
            let inst_res = instantiate_ty(&cand.result_ty, &vmap);
            if unify(&mut s, &inst_res, target_ty).is_err() {
                continue;
            }
            let mut premise_args = Vec::with_capacity(cand.context.len());
            let mut ok = true;
            for ctx_ty in &cand.context {
                let req = s.apply(&instantiate_ty(ctx_ty, &vmap));
                match resolve_implicit(
                    &req,
                    local_implicits,
                    current_scopes,
                    imported_modules,
                    candidates,
                    env,
                    node,
                    depth + 1,
                ) {
                    Ok(dict) => premise_args.push(dict),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let solved = |t: &Ty| infer::replace_metas(&s.apply(t), &Ty::Undetermined);
                let types = vmap.iter().map(|(p, t)| (p.clone(), solved(t)));
                tier_hits.push((
                    specificity_score(&cand.result_ty),
                    ResolvedDict::Call {
                        symbol: cand.symbol.clone(),
                        is_val: cand.is_val && cand.context.is_empty(),
                        types: types.collect(),
                        args: premise_args,
                    },
                    cand.symbol.clone(),
                ));
            }
        }
        if let Some(res) = pick_unique_tier(tier_hits, target_ty, node)? {
            return Ok(res);
        }
    }

    Err(format!(
        "{}:{}: no implicit instance for `{target_ty}`",
        node.span.start.line, node.span.start.column
    ))
}

fn pick_unique_tier(
    mut hits: Vec<(usize, ResolvedDict, String)>,
    target_ty: &Ty,
    node: &CstNode,
) -> Result<Option<ResolvedDict>, String> {
    if hits.is_empty() {
        return Ok(None);
    }
    let best_score = hits.iter().map(|(sc, _, _)| *sc).max().unwrap_or(0);
    hits.retain(|(sc, _, _)| *sc == best_score);
    let mut seen = BTreeSet::new();
    let mut deduped = Vec::new();
    for (_, d, id) in hits {
        if seen.insert(id) {
            deduped.push(d);
        }
    }
    if deduped.len() > 1 {
        return Err(format!(
            "{}:{}: ambiguous given for `{target_ty}`",
            node.span.start.line, node.span.start.column
        ));
    }
    Ok(deduped.into_iter().next())
}

/// Whether all of `node` is `_`.
pub(crate) fn is_underscore(node: &CstNode) -> bool {
    let mut at = node;
    while !at.is_token {
        let mut parts = at.children.iter().filter(|c| match c.is_token {
            true => !c.text.trim().is_empty(),
            false => c.span.start.offset < c.span.end.offset,
        });
        match (parts.next(), parts.next()) {
            (Some(only), None) => at = only,
            _ => return false,
        }
    }
    at.text.trim() == "_"
}

/// Collect direct placeholder `SimpleExpr0` spans (`(start_byte, end_byte)`) inside `node`
/// that make `node` a function: those that no smaller expression holds.
pub fn collect_direct_placeholders(node: &CstNode, out: &mut Vec<(usize, usize)>) {
    if node.kind == "SimpleExpr0"
        && node
            .children
            .iter()
            .any(|c| c.is_token && c.text.trim() == "_")
        && node.child_rule("SimpleRef").is_none()
        && node.child_rule("Literal").is_none()
        && node.child_rule("BlockExpr").is_none()
        && node.child_rule("NewBody").is_none()
    {
        out.push((node.span.start.offset, node.span.end.offset));
        return;
    }
    // A function literal and a block hold the `_` in them.
    if matches!(node.kind.as_str(), "FunParams" | "BlockExpr" | "MatchCases") {
        return;
    }
    if node.kind == "Expr" && node.child_rule("FunParams").is_some() {
        return;
    }
    for ch in &node.children {
        // An `Expr` in `node`, like the argument in `f(_ * 2)`, is a function of its own unless it
        // is only `_` or `_: T`.
        let is_function = match ch.kind.as_str() {
            "Expr" => !is_underscore(ch),
            "PostfixExpr" if node.kind == "ExprInParens" => !is_underscore(ch),
            _ => false,
        };
        if !ch.is_token && !is_function {
            collect_direct_placeholders(ch, out);
        }
    }
}

pub fn symbol_of_module(m: &ModulePath, name: &str) -> String {
    qualified_symbol(m, name)
}
