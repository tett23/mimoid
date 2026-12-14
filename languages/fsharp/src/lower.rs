//! CST -> `FrontendCoreModule` lowering for F# via `libpeghs` (`FSharp.hpeg`).

use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, clean_sym, float_lit, if_else, int, let_in,
    make_con, make_mimoid_entry, make_module, prim, rt_println, simple_fn, str_lit, throw_expr,
    try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{ModuleInterface, NameEnv};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unsupported_declaration};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const FSHARP_GRAMMAR: &str = include_str!("../grammar/FSharp.hpeg");
const FSHARP_TRIVIA: &[&str] = &["Ws", "LineComment", "BlockComment", "Directive"];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(FSHARP_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache FSharp grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, FSHARP_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The F# frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse,
    collect_interface,
    compile_source,
    dump_cst,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, FSHARP_TRIVIA)?.cst)
}

pub fn collect_interface(
    _path: &Path,
    _cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    Ok(ModuleInterface {
        input_index,
        modules: Vec::new(),
    })
}

pub fn compile_source(
    _path: &Path,
    cst: &CstNode,
    _input_index: usize,
    is_entry: bool,
    _env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let mut ctx = LowerCtx::new();
    ctx.lower_file(cst, is_entry)?;
    Ok(make_module("fsharp", ctx.ctors, ctx.funcs.take()))
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
        is_array: bool,
    },
    MutCell {
        cell: String,
        is_float: bool,
        is_array: bool,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        ret_float: bool,
        arity: usize,
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
        }
    }
}

#[derive(Debug, Clone)]
struct RecordDef {
    ctor: String,
    tag: u32,
    fields: Vec<String>,
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: std::rc::Rc<std::cell::RefCell<Vec<FrontendFunc>>>,
    fresh: Fresh,
    /// Union & record constructors: short name -> `(ctor_name, tag, arity)`
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    /// Record definitions indexed by record name + field accessors
    records: Vec<RecordDef>,
    field_accessors: BTreeMap<String, Vec<(String, u32, usize, usize)>>,
    /// Return float metadata for known module functions
    fn_ret_float: BTreeMap<String, bool>,
    /// Parameter count for known functions (excluding lifted closure captures)
    fn_arities: BTreeMap<String, usize>,
    current_module: Option<String>,
    module_fns: BTreeSet<String>,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new() -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("_Cons", TAG_CONS, 2);
        ctors.register_fixed("None", TAG_NONE, 0);
        ctors.register_fixed("Some", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("None".to_owned(), ("None".to_owned(), TAG_NONE, 0));
        known_ctors.insert("Some".to_owned(), ("Some".to_owned(), TAG_SOME, 1));

        Self {
            ctors,
            funcs: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            fresh: Fresh::default(),
            known_ctors,
            records: Vec::new(),
            field_accessors: BTreeMap::new(),
            fn_ret_float: BTreeMap::new(),
            fn_arities: BTreeMap::new(),
            current_module: None,
            module_fns: BTreeSet::new(),
            entry_target: None,
        }
    }

    fn lower_file(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        let Some(fb) = root.child_rule("FileBody") else {
            return Ok(());
        };
        // ADR 0051: only `module X` files are lowered (`#` directives are no-code);
        // a `namespace` or a file without a module header is unsupported.
        if let Some(other) = fb
            .children
            .iter()
            .find(|c| !c.is_token && !matches!(c.kind.as_str(), "NamedModule" | "HashDirective"))
        {
            return Err(unsupported_declaration(other));
        }
        for nm in fb.child_rules("NamedModule") {
            let mod_name = nm
                .child_rule("LongIdent")
                .map(|li| clean_sym(&li.collect_text().trim().replace('.', "__")))
                .unwrap_or_else(|| "Main".to_owned());
            let prev_mod = self.current_module.replace(mod_name.clone());
            let prev_fns = std::mem::take(&mut self.module_fns);

            if let Some(decls_at) = nm.child_rule("ModuleDeclsAt") {
                let decls = decls_at.child_rules("ModuleDecl");
                // Pass 1: register types & function symbols so forward/mutual references resolve cleanly.
                for d in &decls {
                    if let Some(core) = d.child_rule("ModuleDeclCore") {
                        if let Some(tds) = core.child_rule("TypeDefns") {
                            for td in tds.find_all("TypeDefn") {
                                self.register_type_defn(td);
                            }
                        } else if let Some(ld) = core.child_rule("LetDecl")
                            && let Some(la) = ld.child_rule("LetAt")
                        {
                            for b in la.child_rules("Binding") {
                                if let Some((fname, params, ret_f, _)) = parse_binding_head(b) {
                                    self.module_fns.insert(fname.clone());
                                    let sym = clean_sym(&format!("{mod_name}__{fname}"));
                                    self.fn_ret_float.insert(sym.clone(), ret_f);
                                    self.fn_arities.insert(sym, params.len());
                                }
                            }
                        }
                    }
                }
                // Pass 2: lower bindings (ADR 0051).
                // Lowered: `let`. No-code: `open`, `#` directives, `val` signatures,
                // attributes alone, and `type` without member bodies (registered in pass 1).
                // Everything else is an unsupported declaration.
                for d in &decls {
                    let Some(item) = d
                        .child_rule("ModuleDeclCore")
                        .and_then(|core| core.children.iter().find(|c| !c.is_token))
                    else {
                        continue;
                    };
                    match item.kind.as_str() {
                        "OpenDecl" | "HashDirective" | "ValSig" => {}
                        "TypeDefns" => ensure_no_member_bodies(item)?,
                        "LetDecl" => {
                            let la = item
                                .child_rule("LetAt")
                                .ok_or_else(|| unsupported_declaration(item))?;
                            let has_entry_attr = d
                                .child_rule("Attributes")
                                .is_some_and(|a| a.collect_text().contains("EntryPoint"));
                            for b in la.child_rules("Binding") {
                                self.lower_top_binding(b, &mod_name, is_entry, has_entry_attr)?;
                            }
                        }
                        _ => return Err(unsupported_declaration(item)),
                    }
                }
            }

            self.current_module = prev_mod;
            self.module_fns = prev_fns;
        }
        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.borrow().iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.borrow_mut().push(make_mimoid_entry(target));
        }
        Ok(())
    }

    fn register_type_defn(&mut self, td: &CstNode) {
        let Some(tname_n) = td.child_rule("TypeName") else {
            return;
        };
        let tname = tname_n
            .child_rule("LongIdentNoSp")
            .map(|n| n.collect_text().trim().to_owned())
            .unwrap_or_default();
        if let Some(rhs) = td.child_rule("TypeDefnRhs")
            && let Some(tba) = rhs.child_rule("TypeBodyAt")
            && let Some(tr) = tba.child_rule("TypeRepr")
        {
            let ucs = tr.find_all("UnionCase");
            if !ucs.is_empty() {
                for uc in ucs {
                    let Some(cname_tok) = find_first_token_kind(uc, "IdentText") else {
                        continue;
                    };
                    let cname = cname_tok.text.clone();
                    let arity = uc
                        .child_rule("UnionFields")
                        .map(|uf| uf.child_rules("UnionField").len())
                        .unwrap_or(0);
                    let tag = self.ctors.get_or_register(&cname, arity);
                    self.known_ctors
                        .insert(cname.clone(), (cname.clone(), tag, arity));
                    if !tname.is_empty() {
                        self.known_ctors
                            .insert(format!("{tname}__{cname}"), (cname, tag, arity));
                    }
                }
            } else if let Some(rr) = tr.child_rule("RecordRepr")
                && let Some(rfa) = rr.child_rule("RecordFieldsAt")
            {
                let mut fnames = Vec::new();
                for rf in rfa.child_rules("RecordField") {
                    if let Some(tok) = find_first_token_kind(rf, "IdentText") {
                        fnames.push(tok.text.clone());
                    }
                }
                let arity = fnames.len();
                let tag = self.ctors.get_or_register(&tname, arity);
                for (idx, fnm) in fnames.iter().enumerate() {
                    self.field_accessors.entry(fnm.clone()).or_default().push((
                        tname.clone(),
                        tag,
                        arity,
                        idx,
                    ));
                }
                self.records.push(RecordDef {
                    ctor: tname,
                    tag,
                    fields: fnames,
                });
            }
        }
    }

    fn lower_top_binding(
        &mut self,
        b: &CstNode,
        mod_name: &str,
        is_entry: bool,
        has_entry_attr: bool,
    ) -> Result<(), String> {
        let Some((fname, params, ret_f, is_attr_entry)) = parse_binding_head(b) else {
            return Err(unsupported_declaration(b));
        };
        let is_entry_pt = is_entry && (has_entry_attr || is_attr_entry || fname == "main");
        let sym = clean_sym(&format!("{mod_name}__{fname}"));
        self.fn_ret_float.insert(sym.clone(), ret_f);
        self.fn_arities.insert(sym.clone(), params.len());

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut pvars = Vec::with_capacity(params.len());
        for (pname, is_flt, is_arr) in params {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            env.insert(
                pname,
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        let body = if let Some(blk) = b.child_rule("Block") {
            self.lower_block(blk, &env, &scope)?.expr
        } else {
            unit()
        };
        if is_entry_pt {
            if pvars.is_empty() {
                self.entry_target = Some(sym.clone());
            } else {
                let wrap = format!("{sym}_entry0");
                self.entry_target = Some(wrap.clone());
                self.funcs.borrow_mut().push(simple_fn(
                    wrap,
                    true,
                    Vec::new(),
                    app(&sym, vec![int(0); pvars.len()]),
                ));
            }
        }
        self.funcs
            .borrow_mut()
            .push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ba) = blk.child_rule("BlockAt") {
            return self.lower_block_at(ba, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_block_at(
        &mut self,
        ba: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = ba.child_rules("SeqItem");
        self.lower_seq_items(&items, env, scope)
    }

    fn lower_seq_items(
        &mut self,
        items: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if items.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let item = items[0];
        let rest = &items[1..];

        if let Some(la) = item.child_rule("LetAt") {
            let in_block = item.child_rule("BlockAt");
            let mut env_after = env.clone();
            let mut scope_after = scope.clone();

            let bindings = la.child_rules("Binding");
            // Handle local function defs (`Binding` with args) vs variable/mutable bindings (`0` args)
            let mut fn_entries = Vec::new();
            let mut val_entries = Vec::new();
            for b in bindings {
                if is_fn_binding(b) {
                    if let Some((fname, params, ret_f, _)) = parse_binding_head(b) {
                        fn_entries.push((b, fname, params, ret_f));
                    }
                } else {
                    val_entries.push(b);
                }
            }

            if !fn_entries.is_empty() {
                // Pre-register local function names so mutual recursion works.
                let mut placeholders = Vec::new();
                for (b, fname, params, ret_f) in &fn_entries {
                    let prefix = self.current_module.as_deref().unwrap_or("top");
                    let sym = self.fresh.fresh(&format!("{prefix}__{}", clean_sym(fname)));
                    env_after.insert(
                        fname.clone(),
                        Binding::LocalFn {
                            sym: sym.clone(),
                            caps: Vec::new(),
                            ret_float: *ret_f,
                            arity: params.len(),
                        },
                    );
                    placeholders.push((*b, fname.clone(), params.clone(), *ret_f, sym));
                }
                for (b, fname, params, ret_f, sym) in placeholders {
                    let mut inner_env = env_after.clone();
                    let mut inner_scope = scope_after.clone();
                    let mut raw_pvars = Vec::with_capacity(params.len());
                    for (pname, is_flt, is_arr) in params {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                        inner_env.insert(
                            pname,
                            Binding::Val {
                                var: pv.clone(),
                                is_float: is_flt,
                                is_array: is_arr,
                            },
                        );
                        inner_scope.insert(pv.clone());
                        raw_pvars.push(pv);
                    }
                    let tmp_body = if let Some(blk) = b.child_rule("Block") {
                        self.lower_block(blk, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    };
                    let mut bound: BTreeSet<String> = raw_pvars.iter().cloned().collect();
                    let _ = &mut bound;
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&tmp_body, &bound, &mut fvs);
                    let caps: Vec<String> = fvs
                        .into_iter()
                        .filter(|v| scope_after.contains(v))
                        .collect();
                    let final_body = if caps.is_empty() {
                        tmp_body
                    } else {
                        env_after.insert(
                            fname.clone(),
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                                arity: raw_pvars.len(),
                            },
                        );
                        inner_env.insert(
                            fname,
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                                arity: raw_pvars.len(),
                            },
                        );
                        if let Some(blk) = b.child_rule("Block") {
                            self.lower_block(blk, &inner_env, &inner_scope)?.expr
                        } else {
                            unit()
                        }
                    };
                    let arity = raw_pvars.len();
                    let mut full_params = caps.clone();
                    full_params.extend(raw_pvars);
                    self.fn_ret_float.insert(sym.clone(), ret_f);
                    self.fn_arities.insert(sym.clone(), arity);
                    self.funcs
                        .borrow_mut()
                        .push(simple_fn(sym, false, full_params, final_body));
                }
            }

            if let Some(b) = val_entries.first() {
                let is_mut = b.has_token("mutable");
                let rhs = if let Some(blk) = b.child_rule("Block") {
                    self.lower_block(blk, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                if let Some(hp) = b.child_rule("HeadPattern")
                    && let Some(pat_n) = hp.child_rule("Pattern")
                {
                    let pat = self.lower_pattern(pat_n)?;
                    match pat {
                        Pat::Var(raw) => {
                            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            scope_after.insert(vn.clone());
                            let val_e = if is_mut {
                                env_after.insert(
                                    raw,
                                    Binding::MutCell {
                                        cell: vn.clone(),
                                        is_float: rhs.is_float,
                                        is_array: rhs.is_array,
                                    },
                                );
                                prim(PrimOp::RefNew, vec![rhs.expr])
                            } else {
                                env_after.insert(
                                    raw,
                                    Binding::Val {
                                        var: vn.clone(),
                                        is_float: rhs.is_float,
                                        is_array: rhs.is_array,
                                    },
                                );
                                rhs.expr
                            };
                            let tail = if let Some(ib) = in_block {
                                self.lower_block_at(ib, &env_after, &scope_after)?
                            } else {
                                self.lower_seq_items(rest, &env_after, &scope_after)?
                            };
                            return Ok(TypedExpr {
                                expr: let_in(vn, val_e, tail.expr),
                                is_float: tail.is_float,
                                is_array: tail.is_array,
                            });
                        }
                        Pat::Wild => {
                            let vn = self.fresh.fresh("_w");
                            let tail = if let Some(ib) = in_block {
                                self.lower_block_at(ib, &env_after, &scope_after)?
                            } else {
                                self.lower_seq_items(rest, &env_after, &scope_after)?
                            };
                            return Ok(TypedExpr {
                                expr: let_in(vn, rhs.expr, tail.expr),
                                is_float: tail.is_float,
                                is_array: tail.is_array,
                            });
                        }
                        _ => {}
                    }
                }
            }

            if let Some(ib) = in_block {
                return self.lower_block_at(ib, &env_after, &scope_after);
            }
            return self.lower_seq_items(rest, &env_after, &scope_after);
        }

        if let Some(te) = item.child_rule("TypedExpr") {
            let head = self.lower_typed_expr(te, env, scope)?;
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_seq_items(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                is_float: tail.is_float,
                is_array: tail.is_array,
            });
        }

        self.lower_seq_items(rest, env, scope)
    }

    fn lower_typed_expr(
        &mut self,
        te: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ae) = te.child_rule("AssignExpr") {
            return self.lower_assign_expr(ae, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_assign_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let lhs_te = ae
            .child_rule("TupleExpr")
            .ok_or("AssignExpr missing TupleExpr")?;
        if let Some(rhs_ae) = ae.child_rule("AssignExpr") {
            let rhs = self.lower_assign_expr(rhs_ae, env, scope)?;
            return self.lower_assign_target(lhs_te, rhs, env, scope);
        }
        self.lower_tuple_expr(lhs_te, env, scope)
    }

    fn lower_assign_target(
        &mut self,
        lhs_te: &CstNode,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        // Check for variable assignment (`c <- c + 1`) vs array index assignment (`arr.[i] <- v`)
        let atomics = lhs_te.find_all("Atomic");
        if atomics.len() == 1 {
            let at = atomics[0];
            let pfs = at.child_rules("PostFix");
            if pfs.is_empty()
                && let Some(ac) = at.child_rule("AtomCore")
                && let Some(tok) = find_first_token_kind(ac, "IdentText")
                && let Some(Binding::MutCell { cell, .. }) = env.get(&tok.text)
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), rhs.expr],
                )));
            }
            if pfs.len() == 1
                && (pfs[0].has_token(".[") || pfs[0].has_token("["))
                && let Some(ia) = pfs[0].child_rule("IndexArgs")
                && let Some(ie) = ia.child_rule("IndexElem")
                && let Some(re) = ie.child_rule("RangeExpr")
            {
                let arr_e =
                    self.lower_atom_core(at.child_rule("AtomCore").unwrap(), None, env, scope)?;
                let idx_e = self.lower_range_expr(re, env, scope)?;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![arr_e.expr, idx_e.expr, rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_tuple_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("RangeExpr");
        if items.len() == 1 {
            return self.lower_range_expr(items[0], env, scope);
        }
        let mut exprs = Vec::with_capacity(items.len());
        for it in items {
            exprs.push(self.lower_range_expr(it, env, scope)?.expr);
        }
        let n = exprs.len();
        let (tag, cname) = match n {
            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
            k => {
                let nm = format!("_Tuple{k}");
                let t = self.ctors.get_or_register(&nm, k);
                (t, nm)
            }
        };
        Ok(TypedExpr::scalar(make_con(tag, cname, exprs)))
    }

    fn lower_range_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("OrExpr");
        if let Some(first) = items.first() {
            return self.lower_or_expr(first, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_or_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("AndExpr");
        let mut cur = self.lower_and_expr(items[0], env, scope)?;
        for rhs in items.into_iter().skip(1) {
            let r = self.lower_and_expr(rhs, env, scope)?;
            cur = TypedExpr::scalar(if_else(cur.expr, bool_lit(true), r.expr));
        }
        Ok(cur)
    }

    fn lower_and_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("CompareExpr");
        let mut cur = self.lower_compare_expr(items[0], env, scope)?;
        for rhs in items.into_iter().skip(1) {
            let r = self.lower_compare_expr(rhs, env, scope)?;
            cur = TypedExpr::scalar(if_else(cur.expr, r.expr, bool_lit(false)));
        }
        Ok(cur)
    }

    fn lower_compare_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("HatExpr");
        let ops = node.child_rules("CompareOp");
        let first = self.lower_hat_expr(items[0], env, scope)?;
        if ops.is_empty() {
            return Ok(first);
        }
        let mut pairs = Vec::with_capacity(ops.len());
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_hat_expr(rhs_n, env, scope)?;
            pairs.push((op_n.collect_text().trim().to_owned(), r));
        }
        let mut pos = 0;
        let res = fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| match op {
                "|>" => (1, false),
                "<|" => (1, true),
                ">>" | "<<" => (2, false),
                "||" | "or" => (3, false),
                "&&" | "&" => (4, false),
                _ => (5, false),
            },
            &mut |l, op, r| self.combine_fs_compare(l, op, r),
        );
        Ok(res)
    }

    fn combine_fs_compare(&mut self, l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
        match op {
            "|>" => TypedExpr::scalar(mimoid_lang_common::ir::call_closure(r.expr, vec![l.expr])),
            "<|" => TypedExpr::scalar(mimoid_lang_common::ir::call_closure(l.expr, vec![r.expr])),
            ">>" | "<<" => {
                let cv = self.fresh.fresh("_comp");
                let (f1, f2) = if op == ">>" {
                    (l.expr, r.expr)
                } else {
                    (r.expr, l.expr)
                };
                let body = mimoid_lang_common::ir::call_closure(
                    f2,
                    vec![mimoid_lang_common::ir::call_closure(f1, vec![var(&cv)])],
                );
                let mut fvs = BTreeSet::new();
                collect_free_vars(&body, &BTreeSet::from([cv.clone()]), &mut fvs);
                TypedExpr::scalar(self.lift_closure(vec![cv], body, &fvs))
            }
            "||" | "or" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
            "&&" | "&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
            _ => {
                let is_f = l.is_float || r.is_float;
                let le = promote_if_needed(l.expr, l.is_float, is_f);
                let re = promote_if_needed(r.expr, r.is_float, is_f);
                let prim_op = match (op, is_f) {
                    ("=", true) => PrimOp::FEq,
                    ("<>", true) | ("!=", true) => PrimOp::FNe,
                    ("<", true) => PrimOp::FLt,
                    ("<=", true) => PrimOp::FLe,
                    (">", true) => PrimOp::FGt,
                    (">=", true) => PrimOp::FGe,
                    ("=", false) => PrimOp::Eq,
                    ("<>", false) | ("!=", false) => PrimOp::Ne,
                    ("<", false) => PrimOp::Lt,
                    ("<=", false) => PrimOp::Le,
                    (">", false) => PrimOp::Gt,
                    (">=", false) => PrimOp::Ge,
                    _ => PrimOp::Eq,
                };
                TypedExpr::scalar(prim(prim_op, vec![le, re]))
            }
        }
    }

    fn lower_hat_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let cons = node
            .child_rule("ConsExpr")
            .ok_or("HatExpr missing ConsExpr")?;
        self.lower_cons_expr(cons, env, scope)
    }

    fn lower_cons_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let head = self.lower_type_test_expr(
            node.child_rule("TypeTestExpr")
                .ok_or("ConsExpr missing TypeTestExpr")?,
            env,
            scope,
        )?;
        if let Some(tail) = node.child_rule("ConsExpr") {
            let t = self.lower_cons_expr(tail, env, scope)?;
            return Ok(TypedExpr::scalar(make_con(
                TAG_CONS,
                "_Cons",
                vec![head.expr, t.expr],
            )));
        }
        Ok(head)
    }

    fn lower_type_test_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ae = node
            .child_rule("AddExpr")
            .ok_or("TypeTestExpr missing AddExpr")?;
        self.lower_add_expr(ae, env, scope)
    }

    fn lower_add_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("MulExpr");
        let ops = node.child_rules("AddOp");
        let mut cur = self.lower_mul_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_mul_expr(rhs_n, env, scope)?;
            let op_txt = op_n.collect_text();
            let op = op_txt.trim();
            let is_f = cur.is_float || r.is_float;
            let le = promote_if_needed(cur.expr, cur.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("+", true) => PrimOp::FAdd,
                ("-", true) => PrimOp::FSub,
                ("+", false) => PrimOp::Add,
                ("-", false) => PrimOp::Sub,
                _ => PrimOp::Add,
            };
            cur = TypedExpr {
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
            };
        }
        Ok(cur)
    }

    fn lower_mul_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let items = node.child_rules("PowExpr");
        let ops = node.child_rules("MulOp");
        let mut cur = self.lower_pow_expr(items[0], env, scope)?;
        for (op_n, rhs_n) in ops.into_iter().zip(items.into_iter().skip(1)) {
            let r = self.lower_pow_expr(rhs_n, env, scope)?;
            let op_txt = op_n.collect_text();
            let op = op_txt.trim();
            let is_f = cur.is_float || r.is_float;
            let le = promote_if_needed(cur.expr, cur.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let prim_op = match (op, is_f) {
                ("*", true) => PrimOp::FMul,
                ("/", true) => PrimOp::FDiv,
                ("*", false) => PrimOp::Mul,
                ("/", false) => PrimOp::Div,
                ("%", false) => PrimOp::Mod,
                _ => PrimOp::Mul,
            };
            cur = TypedExpr {
                expr: prim(prim_op, vec![le, re]),
                is_float: is_f,
                is_array: false,
            };
        }
        Ok(cur)
    }

    fn lower_pow_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let pe = node
            .child_rule("PrefixExpr")
            .ok_or("PowExpr missing PrefixExpr")?;
        self.lower_prefix_expr(pe, env, scope)
    }

    fn lower_prefix_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(po) = node.child_rule("PrefixOp")
            && let Some(inner) = node.child_rule("PrefixExpr")
        {
            let rhs = self.lower_prefix_expr(inner, env, scope)?;
            let op_txt = po.collect_text();
            let op = op_txt.trim();
            if op == "-" {
                return Ok(if rhs.is_float {
                    TypedExpr::float(prim(PrimOp::FNeg, vec![rhs.expr]))
                } else {
                    TypedExpr::scalar(prim(PrimOp::Neg, vec![rhs.expr]))
                });
            }
            if op == "not" || op == "!" {
                return Ok(TypedExpr::scalar(if_else(
                    rhs.expr,
                    bool_lit(false),
                    bool_lit(true),
                )));
            }
            return Ok(rhs);
        }
        if let Some(ke) = node.child_rule("KeywordExpr") {
            return self.lower_keyword_expr(ke, env, scope);
        }
        if let Some(ae) = node.child_rule("AppExpr") {
            return self.lower_app_expr(ae, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_keyword_expr(
        &mut self,
        ke: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ie) = ke.child_rule("IfExpr") {
            let bas = ie.child_rules("BlockAt");
            let cond = self.lower_block_at(bas[0], env, scope)?.expr;
            let then_t = self.lower_block_at(bas[1], env, scope)?;
            let elifs = ie.child_rules("ElifBranch");
            let mut else_t = if let Some(eb) = ie.child_rule("ElseBranch")
                && let Some(eba) = eb.child_rule("BlockAt")
            {
                self.lower_block_at(eba, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            for el in elifs.into_iter().rev() {
                let ebas = el.child_rules("BlockAt");
                let ec = self.lower_block_at(ebas[0], env, scope)?.expr;
                let et = self.lower_block_at(ebas[1], env, scope)?;
                else_t = TypedExpr {
                    expr: if_else(ec, et.expr, else_t.expr),
                    is_float: et.is_float || else_t.is_float,
                    is_array: et.is_array || else_t.is_array,
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
                is_array: then_t.is_array || else_t.is_array,
            });
        }

        if let Some(me) = ke.child_rule("MatchExpr") {
            let scrut = self
                .lower_block_at(me.child_rule("BlockAt").unwrap(), env, scope)?
                .expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let cs = me.child_rule("Clauses").unwrap();
            let body = self.lower_clauses(&sv, cs, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(te) = ke.child_rule("TryExpr") {
            let bas = te.child_rules("BlockAt");
            let try_t = self.lower_block_at(bas[0], env, scope)?;
            if let Some(cs) = te.child_rule("Clauses") {
                let ex_v = self.fresh.fresh("_ex");
                let mut s2 = scope.clone();
                s2.insert(ex_v.clone());
                let handler_e = self.lower_clauses(&ex_v, cs, env, &s2)?;
                return Ok(TypedExpr {
                    expr: try_catch(try_t.expr, ex_v, handler_e),
                    is_float: try_t.is_float,
                    is_array: try_t.is_array,
                });
            }
            return Ok(try_t);
        }

        if ke.has_token("while") {
            let bas = ke.child_rules("BlockAt");
            let cond = self.lower_block_at(bas[0], env, scope)?.expr;
            let body = self.lower_block_at(bas[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        if let Some(fe) = ke.child_rule("ForExpr") {
            let var_name = fe
                .child_rule("Pattern")
                .and_then(|p| find_first_token_kind(p, "IdentText"))
                .map(|t| t.text.clone())
                .unwrap_or_else(|| "_i".to_owned());
            let tes = fe.child_rules("TypedExpr");
            let lo = self.lower_typed_expr(tes[0], env, scope)?.expr;
            let hi = self.lower_typed_expr(tes[1], env, scope)?.expr;
            let down = fe.has_token("downto");

            let cell_v = self.fresh.fresh(&format!("_{}_cell", clean_sym(&var_name)));
            let hi_v = self.fresh.fresh("_hi");
            let iter_v = self.fresh.fresh(&format!("_{}", clean_sym(&var_name)));
            let mut env2 = env.clone();
            env2.insert(
                var_name,
                Binding::Val {
                    var: iter_v.clone(),
                    is_float: false,
                    is_array: false,
                },
            );
            let mut scope2 = scope.clone();
            scope2.insert(cell_v.clone());
            scope2.insert(hi_v.clone());
            scope2.insert(iter_v.clone());

            let fb = fe.child_rule("ForBody").unwrap();
            let body_e = self
                .lower_block_at(fb.child_rule("BlockAt").unwrap(), &env2, &scope2)?
                .expr;
            let step_expr = prim(
                if down { PrimOp::Sub } else { PrimOp::Add },
                vec![var(&iter_v), int(1)],
            );
            let loop_body = let_in(
                &iter_v,
                prim(PrimOp::RefGet, vec![var(&cell_v)]),
                let_in(
                    self.fresh.fresh("_fb"),
                    body_e,
                    prim(PrimOp::RefSet, vec![var(&cell_v), step_expr]),
                ),
            );
            let cond = prim(
                if down { PrimOp::Ge } else { PrimOp::Le },
                vec![prim(PrimOp::RefGet, vec![var(&cell_v)]), var(&hi_v)],
            );
            return Ok(TypedExpr::scalar(let_in(
                &cell_v,
                prim(PrimOp::RefNew, vec![lo]),
                let_in(&hi_v, hi, while_loop(cond, loop_body)),
            )));
        }

        if let Some(ba) = ke.child_rule("BlockAt")
            && let Some(la) = ke.child_rule("LetAt")
        {
            // let ... in ... as KeywordExpr
            let _ = la;
            return self.lower_block_at(ba, env, scope);
        }

        if ke.has_token("fun")
            && let Some(ba) = ke.child_rule("BlockAt")
        {
            let mut env2 = env.clone();
            let mut scope2 = scope.clone();
            let mut pvars = Vec::new();
            for ap in ke.child_rules("AtomicPattern") {
                let p = self.lower_atomic_pattern(ap)?;
                let raw = match p {
                    Pat::Var(v) => v,
                    _ => "_".to_owned(),
                };
                let pv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                env2.insert(
                    raw,
                    Binding::Val {
                        var: pv.clone(),
                        is_float: false,
                        is_array: false,
                    },
                );
                scope2.insert(pv.clone());
                pvars.push(pv);
            }
            let body_e = self.lower_block_at(ba, &env2, &scope2)?.expr;
            return Ok(TypedExpr::scalar(self.lift_closure(pvars, body_e, scope)));
        }

        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ah = ae.child_rule("AppHead").ok_or("AppExpr missing AppHead")?;
        let arg_nodes = ae.child_rules("ArgExpr");

        if arg_nodes.is_empty() {
            return self.lower_app_head(ah, env, scope);
        }

        let mut args = Vec::with_capacity(arg_nodes.len());
        for an in arg_nodes {
            args.push(self.lower_arg_expr(an, env, scope)?);
        }

        if let Some(at) = ah.child_rule("Atomic") {
            let head_path = atomic_simple_path(at);
            if let Some(path) = head_path {
                return Ok(self.lower_fsharp_call(&path, args, env));
            }
        }

        let callee = self.lower_app_head(ah, env, scope)?;
        Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
            callee.expr,
            args.into_iter().map(|a| a.expr).collect(),
        )))
    }

    fn lower_fsharp_call(
        &mut self,
        path: &[String],
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
    ) -> TypedExpr {
        let joined = path.join(".");
        if joined == "printfn" {
            // printfn "%d" val / printfn "%s" val / printfn "text"
            let arg_e = if args.len() >= 2 {
                if let FrontendExpr::StrLit(ref fmt) = args[0].expr
                    && fmt.contains("%s")
                {
                    args[1].expr.clone()
                } else {
                    prim(PrimOp::IntToStr, vec![args[1].expr.clone()])
                }
            } else if args.len() == 1 {
                args[0].expr.clone()
            } else {
                str_lit("")
            };
            return TypedExpr::scalar(rt_println(arg_e, &mut self.fresh));
        }
        if joined == "Array.zeroCreate" {
            let n = args
                .into_iter()
                .next()
                .map(|a| a.expr)
                .unwrap_or_else(|| int(0));
            return TypedExpr::array(prim(PrimOp::ArrayNew, vec![n, int(0)]));
        }
        if joined == "Array.length" && args.len() == 1 {
            return TypedExpr::scalar(prim(
                PrimOp::ArrayLen,
                vec![args.into_iter().next().unwrap().expr],
            ));
        }
        if joined == "int" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return TypedExpr::scalar(if a.is_float {
                prim(PrimOp::FloatToInt, vec![a.expr])
            } else {
                a.expr
            });
        }
        if joined == "float" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            return TypedExpr::float(if a.is_float {
                a.expr
            } else {
                prim(PrimOp::IntToFloat, vec![a.expr])
            });
        }
        if joined == "abs" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            if a.is_float {
                return TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr]));
            }
            let av = self.fresh.fresh("_abs");
            return TypedExpr::scalar(let_in(
                &av,
                a.expr,
                if_else(
                    prim(PrimOp::Lt, vec![var(&av), int(0)]),
                    prim(PrimOp::Neg, vec![var(&av)]),
                    var(&av),
                ),
            ));
        }
        if joined == "round" && args.len() == 1 {
            let a = args.into_iter().next().unwrap();
            let rv = self.fresh.fresh("_rnd");
            return TypedExpr::scalar(let_in(
                &rv,
                a.expr,
                if_else(
                    prim(PrimOp::FGe, vec![var(&rv), float_lit(0.0)]),
                    prim(
                        PrimOp::FloatToInt,
                        vec![prim(PrimOp::FAdd, vec![var(&rv), float_lit(0.5)])],
                    ),
                    prim(
                        PrimOp::FloatToInt,
                        vec![prim(PrimOp::FSub, vec![var(&rv), float_lit(0.5)])],
                    ),
                ),
            ));
        }
        if joined == "fst" && args.len() == 1 {
            return self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 0);
        }
        if joined == "snd" && args.len() == 1 {
            return self.extract_tuple_elem(args.into_iter().next().unwrap().expr, 1);
        }
        if joined == "failwith" || joined == "raise" {
            let a = args
                .into_iter()
                .next()
                .map(|x| x.expr)
                .unwrap_or_else(|| int(1));
            return TypedExpr::scalar(throw_expr(a));
        }
        if path.len() == 1 {
            let raw = &path[0];
            if raw == "Some" && args.len() == 1 {
                return TypedExpr::scalar(make_con(
                    TAG_SOME,
                    "Some",
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
            if let Some(Binding::LocalFn {
                sym,
                caps,
                ret_float,
                arity,
            }) = env.get(raw)
            {
                let sym = sym.clone();
                let caps = caps.clone();
                let ret_float = *ret_float;
                let arity = *arity;
                if args.len() < arity {
                    let rem = arity - args.len();
                    return self.partial_apply(&sym, &caps, args, rem);
                }
                let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
                call_args.extend(args.into_iter().map(|a| a.expr));
                return TypedExpr {
                    expr: app(sym, call_args),
                    is_float: ret_float,
                    is_array: false,
                };
            }
            if let Some(Binding::Val { var: v, .. }) = env.get(raw) {
                return TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                    var(v),
                    args.into_iter().map(|a| a.expr).collect(),
                ));
            }
            if let Some((cname, tag, arity)) = self.known_ctors.get(raw).cloned() {
                let mut fields: Vec<FrontendExpr> = args.into_iter().map(|a| a.expr).collect();
                if fields.len() == 1
                    && arity > 1
                    && let FrontendExpr::MakeCon {
                        fields: tuple_fields,
                        ..
                    } = &fields[0]
                    && tuple_fields.len() == arity
                {
                    fields = tuple_fields.clone();
                }
                return TypedExpr::scalar(make_con(tag, cname, fields));
            }
            if self.module_fns.contains(raw)
                && let Some(ref m) = self.current_module
            {
                let sym = clean_sym(&format!("{m}__{raw}"));
                let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
                if let Some(&arity) = self.fn_arities.get(&sym)
                    && args.len() < arity
                {
                    let rem = arity - args.len();
                    return self.partial_apply(&sym, &[], args, rem);
                }
                return TypedExpr {
                    expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                    is_float: ret_f,
                    is_array: false,
                };
            }
        }
        let full = path.join("__");
        let sym = clean_sym(&full);
        let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
        if let Some(&arity) = self.fn_arities.get(&sym)
            && args.len() < arity
        {
            let rem = arity - args.len();
            return self.partial_apply(&sym, &[], args, rem);
        }
        TypedExpr {
            expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
            is_float: ret_f,
            is_array: false,
        }
    }

    fn extract_tuple_elem(&mut self, tup: FrontendExpr, idx: usize) -> TypedExpr {
        let mut alts = Vec::new();
        for (arity, tag, cname) in [
            (2, TAG_TUPLE2, "_Tuple2"),
            (3, TAG_TUPLE3, "_Tuple3"),
            (4, TAG_TUPLE4, "_Tuple4"),
        ] {
            if idx < arity {
                let binds: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_tp")).collect();
                let body = var(&binds[idx]);
                alts.push(FrontendAlt {
                    tag,
                    ctor_name: cname.to_owned(),
                    bindings: binds,
                    body,
                });
            }
        }
        TypedExpr::scalar(case_expr(tup, alts, None))
    }

    fn lower_arg_expr(
        &mut self,
        an: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let inner = self.lower_atomic(an.child_rule("Atomic").unwrap(), env, scope)?;
        if let Some(apo) = an.child_rule("AdjacentPrefixOp")
            && apo.collect_text().trim() == "-"
        {
            return Ok(if inner.is_float {
                TypedExpr::float(prim(PrimOp::FNeg, vec![inner.expr]))
            } else {
                TypedExpr::scalar(prim(PrimOp::Neg, vec![inner.expr]))
            });
        }
        Ok(inner)
    }

    fn lower_app_head(
        &mut self,
        ah: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(at) = ah.child_rule("Atomic") {
            return self.lower_atomic(at, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_atomic(
        &mut self,
        at: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let ac = at.child_rule("AtomCore").ok_or("Atomic missing AtomCore")?;
        let pfs = at.child_rules("PostFix");
        if pfs.is_empty() {
            return self.lower_atom_core(ac, None, env, scope);
        }

        // Check static qualified path like `FsLib.runContainersState` or `RBTree.Node(...)`
        if let Some(base_tok) = atomic_base_ident(ac)
            && env.get(&base_tok).is_none()
            && pfs
                .iter()
                .all(|pf| pf.has_token(".") || pf.child_rule("TypeArgsAdj").is_some())
        {
            let mut parts = vec![base_tok];
            for pf in &pfs {
                if let Some(dt) = pf.child_rule("DotTarget") {
                    parts.push(dot_target_name(dt));
                }
            }
            if parts.len() >= 2 {
                let full = parts.join("__");
                if let Some((cname, tag, 0)) = self.known_ctors.get(&full).cloned() {
                    return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
                }
                let sym = clean_sym(&full);
                if let Some(&arity) = self.fn_arities.get(&sym)
                    && arity > 0
                {
                    return Ok(TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        Vec::new(),
                    )));
                }
                return Ok(TypedExpr::scalar(var(sym)));
            }
        }

        // Check `Node(B, l, k, v, r)` where AtomCore is Ident and PostFix[0] is `(ParenBody)`
        if let Some(base_tok) = atomic_base_ident(ac)
            && env.get(&base_tok).is_none()
            && !pfs.is_empty()
            && pfs[0].has_token("(")
        {
            let arg_t = if let Some(pb) = pfs[0].child_rule("ParenBody")
                && let Some(ba) = pb.child_rule("BlockAt")
            {
                vec![self.lower_block_at(ba, env, scope)?]
            } else {
                Vec::new()
            };
            let mut res = self.lower_fsharp_call(&[base_tok], arg_t, env);
            for pf in &pfs[1..] {
                res = self.apply_postfix(res, pf, env, scope)?;
            }
            return Ok(res);
        }

        let mut cur = self.lower_atom_core(ac, None, env, scope)?;
        for pf in pfs {
            cur = self.apply_postfix(cur, pf, env, scope)?;
        }
        Ok(cur)
    }

    fn apply_postfix(
        &mut self,
        recv: TypedExpr,
        pf: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if pf.child_rule("TypeArgsAdj").is_some() {
            return Ok(recv);
        }
        if (pf.has_token(".[") || pf.has_token("["))
            && let Some(ia) = pf.child_rule("IndexArgs")
            && let Some(ie) = ia.child_rule("IndexElem")
            && let Some(re) = ie.child_rule("RangeExpr")
        {
            let idx = self.lower_range_expr(re, env, scope)?;
            return Ok(TypedExpr::scalar(prim(
                if recv.is_array {
                    PrimOp::ArrayGet
                } else {
                    PrimOp::StrByteAt
                },
                vec![recv.expr, idx.expr],
            )));
        }
        if let Some(dt) = pf.child_rule("DotTarget") {
            let prop = dot_target_name(dt);
            if prop == "Length" {
                return Ok(TypedExpr::scalar(if recv.is_array {
                    prim(PrimOp::ArrayLen, vec![recv.expr])
                } else {
                    prim(PrimOp::StrLen, vec![recv.expr])
                }));
            }
            if let Some(cands) = self.field_accessors.get(&prop) {
                let mut alts = Vec::with_capacity(cands.len());
                for (cname, tag, arity, idx) in cands {
                    let binds: Vec<String> = (0..*arity).map(|_| self.fresh.fresh("_rf")).collect();
                    let body = var(&binds[*idx]);
                    alts.push(FrontendAlt {
                        tag: *tag,
                        ctor_name: cname.clone(),
                        bindings: binds,
                        body,
                    });
                }
                return Ok(TypedExpr::scalar(case_expr(recv.expr, alts, None)));
            }
        }
        if pf.has_token("(") {
            let arg = if let Some(pb) = pf.child_rule("ParenBody")
                && let Some(ba) = pb.child_rule("BlockAt")
            {
                vec![self.lower_block_at(ba, env, scope)?.expr]
            } else {
                vec![unit()]
            };
            return Ok(TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                recv.expr, arg,
            )));
        }
        Ok(recv)
    }

    fn lower_atom_core(
        &mut self,
        ac: &CstNode,
        _extra: Option<&CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if ac.collect_text().trim() == "[]" {
            return Ok(TypedExpr::scalar(make_con(TAG_NIL, "Nil", Vec::new())));
        }
        if let Some(pb) = ac.child_rule("ParenBody") {
            if let Some(ba) = pb.child_rule("BlockAt") {
                return self.lower_block_at(ba, env, scope);
            }
            return Ok(TypedExpr::scalar(unit()));
        }
        if ac.has_token("(") && ac.child_rule("ParenBody").is_none() {
            return Ok(TypedExpr::scalar(unit()));
        }
        if let Some(bb) = ac.child_rule("BraceBody")
            && let Some(rfs) = bb.child_rule("RecordExprFieldsAt")
        {
            let mut field_vals = BTreeMap::new();
            for rf in rfs.child_rules("RecordExprField") {
                if let Some(li) = rf.child_rule("LongIdent")
                    && let Some(va) = rf.child_rule("ValueAt")
                {
                    let fnm = li.collect_text().trim().to_owned();
                    let items = va.child_rules("SeqItem");
                    let val = self.lower_seq_items(&items, env, scope)?;
                    field_vals.insert(fnm, val.expr);
                }
            }
            for rec in &self.records {
                if rec.fields.len() == field_vals.len()
                    && rec.fields.iter().all(|f| field_vals.contains_key(f))
                {
                    let args: Vec<FrontendExpr> = rec
                        .fields
                        .iter()
                        .map(|f| field_vals.get(f).cloned().unwrap_or_else(unit))
                        .collect();
                    return Ok(TypedExpr::scalar(make_con(rec.tag, rec.ctor.clone(), args)));
                }
            }
        }
        if let Some(c) = ac.child_rule("Const") {
            return lower_const(c);
        }
        if let Some(ka) = ac.child_rule("KeywordAtom") {
            let txt = ka.collect_text();
            return Ok(match txt.trim() {
                "true" => TypedExpr::scalar(bool_lit(true)),
                "false" => TypedExpr::scalar(bool_lit(false)),
                "null" => TypedExpr::scalar(int(0)),
                _ => TypedExpr::scalar(unit()),
            });
        }
        if let Some(tok) = find_first_token_kind(ac, "IdentText") {
            let id = &tok.text;
            if id == "None" {
                return Ok(TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())));
            }
            if let Some(b) = env.get(id) {
                return Ok(self.eval_binding(b));
            }
            if let Some((cname, tag, 0)) = self.known_ctors.get(id).cloned() {
                return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
            }
            if self.module_fns.contains(id)
                && let Some(ref m) = self.current_module
            {
                let sym = clean_sym(&format!("{m}__{id}"));
                let ret_f = self.fn_ret_float.get(&sym).copied().unwrap_or(false);
                let arity = self.fn_arities.get(&sym).copied().unwrap_or(0);
                if arity > 0 {
                    return Ok(TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        Vec::new(),
                    )));
                }
                return Ok(TypedExpr {
                    expr: app(sym, Vec::new()),
                    is_float: ret_f,
                    is_array: false,
                });
            }
            return Ok(TypedExpr::scalar(var(clean_sym(id))));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn partial_apply(
        &mut self,
        sym: &str,
        caps: &[String],
        args: Vec<TypedExpr>,
        remaining: usize,
    ) -> TypedExpr {
        if args.is_empty() {
            return TypedExpr::scalar(mimoid_lang_common::ir::closure(
                sym,
                caps.iter().map(var).collect(),
            ));
        }
        let mut arg_vars = Vec::with_capacity(args.len());
        let mut arg_exprs = Vec::with_capacity(args.len());
        for a in args {
            arg_vars.push(self.fresh.fresh("_pa"));
            arg_exprs.push(a.expr);
        }
        let mut extra_params = Vec::with_capacity(remaining);
        for _ in 0..remaining {
            extra_params.push(self.fresh.fresh("_px"));
        }
        let mut call_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
        call_args.extend(arg_vars.iter().map(var));
        call_args.extend(extra_params.iter().map(var));

        let mut env_vars: Vec<String> = caps.to_vec();
        env_vars.extend(arg_vars.iter().cloned());
        let mut full_params = env_vars.clone();
        full_params.extend(extra_params);
        let lam_name = self.fresh.fresh("_pa_fn");
        self.funcs.borrow_mut().push(simple_fn(
            &lam_name,
            false,
            full_params,
            app(sym, call_args),
        ));
        let clo =
            mimoid_lang_common::ir::closure(lam_name, env_vars.into_iter().map(var).collect());
        TypedExpr::scalar(
            arg_vars
                .into_iter()
                .zip(arg_exprs)
                .rev()
                .fold(clo, |acc, (v, e)| let_in(v, e, acc)),
        )
    }

    fn eval_binding(&self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val {
                var: v,
                is_float,
                is_array,
            } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_array: *is_array,
            },
            Binding::MutCell {
                cell,
                is_float,
                is_array,
            } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_float: *is_float,
                is_array: *is_array,
            },
            Binding::LocalFn {
                sym,
                caps,
                ret_float,
                arity,
            } => {
                if *arity > 0 {
                    TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        caps.iter().map(var).collect(),
                    ))
                } else {
                    TypedExpr {
                        expr: app(sym, caps.iter().map(var).collect()),
                        is_float: *ret_float,
                        is_array: false,
                    }
                }
            }
        }
    }

    fn lower_clauses(
        &mut self,
        sv: &str,
        cs: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let ca = cs.child_rule("ClausesAt").unwrap();
        let clauses = ca.child_rules("Clause");
        let mut arms: Vec<PatArm<'static>> = Vec::with_capacity(clauses.len());
        for cl in clauses {
            let pat = self.lower_pattern(cl.child_rule("Pattern").unwrap())?;
            let ba_cloned = cl.child_rule("BlockAt").cloned();
            let guard_te = cl.child_rule("TypedExpr").cloned();
            let oe = env.clone();
            let ctors_s = self.ctors.clone();
            let known_s = self.known_ctors.clone();
            let recs_s = self.records.clone();
            let fields_s = self.field_accessors.clone();
            let funcs_s = self.funcs.clone();
            let rf_s = self.fn_ret_float.clone();
            let fa_s = self.fn_arities.clone();
            let mod_s = self.current_module.clone();
            let mfns_s = self.module_fns.clone();

            let guard_cb = guard_te.map(|gte| {
                let funcs2 = funcs_s.clone();
                let oe2 = oe.clone();
                let cs2 = ctors_s.clone();
                let ks2 = known_s.clone();
                let rs2 = recs_s.clone();
                let fs2 = fields_s.clone();
                let rf2 = rf_s.clone();
                let fa2 = fa_s.clone();
                let md2 = mod_s.clone();
                let mf2 = mfns_s.clone();
                Box::new(
                    move |p_env: &BTreeMap<String, String>,
                          p_scope: &BTreeSet<String>,
                          fr: &mut Fresh| {
                        let mut sub = LowerCtx {
                            ctors: cs2,
                            funcs: funcs2,
                            fresh: fr.clone(),
                            known_ctors: ks2,
                            records: rs2,
                            field_accessors: fs2,
                            fn_ret_float: rf2,
                            fn_arities: fa2,
                            current_module: md2,
                            module_fns: mf2,
                            entry_target: None,
                        };
                        let mut env2 = oe2;
                        for (k, v) in p_env {
                            env2.insert(
                                k.clone(),
                                Binding::Val {
                                    var: v.clone(),
                                    is_float: false,
                                    is_array: false,
                                },
                            );
                        }
                        let r = sub.lower_typed_expr(&gte, &env2, p_scope);
                        *fr = sub.fresh;
                        r.map(|t| t.expr).unwrap_or_else(|_| bool_lit(false))
                    },
                )
                    as Box<
                        dyn FnOnce(
                            &BTreeMap<String, String>,
                            &BTreeSet<String>,
                            &mut Fresh,
                        ) -> FrontendExpr,
                    >
            });

            arms.push((
                pat,
                guard_cb,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        ctors: ctors_s,
                        funcs: funcs_s,
                        fresh: fr.clone(),
                        known_ctors: known_s,
                        records: recs_s,
                        field_accessors: fields_s,
                        fn_ret_float: rf_s,
                        fn_arities: fa_s,
                        current_module: mod_s,
                        module_fns: mfns_s,
                        entry_target: None,
                    };
                    let mut env2 = oe;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                                is_array: false,
                            },
                        );
                    }
                    let e = ba_cloned
                        .as_ref()
                        .map(|ba| {
                            sub.lower_block_at(ba, &env2, p_scope)
                                .map(|t| t.expr)
                                .unwrap_or_else(|_| unit())
                        })
                        .unwrap_or_else(unit);
                    *fr = sub.fresh;
                    e
                }),
            ));
        }
        let empty = BTreeMap::new();
        Ok(compile_pat_arms(sv, arms, &empty, scope, &mut self.fresh))
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        let ors = pn.child_rules("PatternOr");
        let p = self.lower_pattern_or(ors[0])?;
        if ors.len() > 1 {
            let outer_as = ors[1].collect_text().trim().to_owned();
            if !outer_as.is_empty() && outer_as != "_" {
                return Ok(Pat::As(outer_as, Box::new(p)));
            }
        }
        Ok(p)
    }

    fn lower_pattern_or(&mut self, po: &CstNode) -> Result<Pat, String> {
        let ands = po.child_rules("PatternAnd");
        let mut iter = ands.into_iter().map(|a| self.lower_pattern_and(a));
        let first = iter.next().transpose()?.unwrap_or(Pat::Wild);
        iter.try_fold(first, |acc, n| Ok(Pat::Or(Box::new(acc), Box::new(n?))))
    }

    fn lower_pattern_and(&mut self, pa: &CstNode) -> Result<Pat, String> {
        let tups = pa.child_rules("PatternTuple");
        self.lower_pattern_tuple(tups[0])
    }

    fn lower_pattern_tuple(&mut self, pt: &CstNode) -> Result<Pat, String> {
        let items = pt.child_rules("PatternTyped");
        if items.len() == 1 {
            return self.lower_pattern_typed(items[0]);
        }
        let mut args = Vec::with_capacity(items.len());
        for it in items {
            args.push(self.lower_pattern_typed(it)?);
        }
        let (tag, cname) = match args.len() {
            2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
            3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
            4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
            k => {
                let nm = format!("_Tuple{k}");
                let t = self.ctors.get_or_register(&nm, k);
                (t, nm)
            }
        };
        Ok(Pat::Con {
            ctor: cname,
            tag,
            args,
        })
    }

    fn lower_pattern_typed(&mut self, pt: &CstNode) -> Result<Pat, String> {
        self.lower_pattern_cons(pt.child_rule("PatternCons").unwrap())
    }

    fn lower_pattern_cons(&mut self, pc: &CstNode) -> Result<Pat, String> {
        let pa = self.lower_pattern_app(pc.child_rule("PatternApp").unwrap())?;
        if let Some(tail) = pc.child_rule("PatternCons") {
            let t = self.lower_pattern_cons(tail)?;
            return Ok(Pat::Con {
                ctor: "_Cons".to_owned(),
                tag: TAG_CONS,
                args: vec![pa, t],
            });
        }
        Ok(pa)
    }

    fn lower_pattern_app(&mut self, pa: &CstNode) -> Result<Pat, String> {
        if let Some(ph) = pa.child_rule("PatternHead") {
            let raw = ph.collect_text().trim().to_owned();
            let aps = pa.child_rules("AtomicPattern");
            let mut arg_pats = Vec::with_capacity(aps.len());
            for a in aps {
                arg_pats.push(self.lower_atomic_pattern(a)?);
            }
            if raw == "Some" {
                return Ok(Pat::Con {
                    ctor: "Some".to_owned(),
                    tag: TAG_SOME,
                    args: arg_pats,
                });
            }
            let (cname, tag, arity) = if let Some(entry) = self.known_ctors.get(&raw) {
                entry.clone()
            } else {
                let t = self.ctors.get_or_register(&raw, arg_pats.len());
                (raw.clone(), t, arg_pats.len())
            };
            if arg_pats.len() == 1
                && arity > 1
                && let Pat::Con { args: tup_args, .. } = &arg_pats[0]
                && tup_args.len() == arity
            {
                arg_pats = tup_args.clone();
            }
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: arg_pats,
            });
        }
        if let Some(ap) = pa.child_rule("AtomicPattern") {
            return self.lower_atomic_pattern(ap);
        }
        Ok(Pat::Wild)
    }

    fn lower_atomic_pattern(&mut self, ap: &CstNode) -> Result<Pat, String> {
        if ap.collect_text().trim() == "[]" {
            return Ok(Pat::Con {
                ctor: "Nil".to_owned(),
                tag: TAG_NIL,
                args: Vec::new(),
            });
        }
        if let Some(p) = ap.child_rule("Pattern") {
            return self.lower_pattern(p);
        }
        if let Some(sc) = ap.child_rule("SConst") {
            let te = lower_const_text(&sc.collect_text())?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if let Some(li) = ap.child_rule("LongIdent") {
            let txt = li.collect_text().trim().to_owned();
            if txt == "None" {
                return Ok(Pat::Con {
                    ctor: "None".to_owned(),
                    tag: TAG_NONE,
                    args: Vec::new(),
                });
            }
            if let Some((cname, tag, _)) = self.known_ctors.get(&txt).cloned() {
                return Ok(Pat::Con {
                    ctor: cname,
                    tag,
                    args: Vec::new(),
                });
            }
            return Ok(Pat::Var(txt));
        }
        Ok(Pat::Wild)
    }

    fn lift_closure(
        &mut self,
        params: Vec<String>,
        body: FrontendExpr,
        outer_scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        let bound: BTreeSet<String> = params.iter().cloned().collect();
        let mut fvs = BTreeSet::new();
        collect_free_vars(&body, &bound, &mut fvs);
        let caps: Vec<String> = fvs
            .into_iter()
            .filter(|v| outer_scope.contains(v))
            .collect();
        let lam_name = self.fresh.fresh("_lam");
        let mut full_params = caps.clone();
        full_params.extend(params);
        self.funcs
            .borrow_mut()
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn lower_const(c: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_first_token_kind(c, "CharLit") {
        let s = tok.text.strip_suffix('B').unwrap_or(&tok.text);
        let inner = s
            .strip_prefix('\'')
            .and_then(|x| x.strip_suffix('\''))
            .unwrap_or("");
        let decoded = unescape_string(inner);
        return Ok(TypedExpr::scalar(int(decoded
            .chars()
            .next()
            .map(|ch| ch as i64)
            .unwrap_or(0))));
    }
    if let Some(tok) = find_first_token_kind(c, "StringLit") {
        let s = tok.text.strip_suffix('B').unwrap_or(&tok.text);
        let decoded = if let Some(inner) = s
            .strip_prefix("\"\"\"")
            .and_then(|x| x.strip_suffix("\"\"\""))
        {
            inner.to_owned()
        } else if let Some(inner) = s.strip_prefix("@\"").and_then(|x| x.strip_suffix('"')) {
            inner.replace("\"\"", "\"")
        } else if let Some(inner) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            unescape_string(inner)
        } else {
            s.to_owned()
        };
        return Ok(TypedExpr::scalar(str_lit(decoded)));
    }
    lower_const_text(&c.collect_text())
}

fn lower_const_text(raw: &str) -> Result<TypedExpr, String> {
    let t = raw.trim();
    if t == "true" {
        return Ok(TypedExpr::scalar(bool_lit(true)));
    }
    if t == "false" {
        return Ok(TypedExpr::scalar(bool_lit(false)));
    }
    if t == "null" {
        return Ok(TypedExpr::scalar(int(0)));
    }
    let neg = t.starts_with('-');
    let body = t.strip_prefix('-').unwrap_or(t);
    let clean: String = body
        .chars()
        .filter(|c| {
            *c != '_' && !c.is_ascii_alphabetic()
                || *c == 'e'
                || *c == 'E'
                || *c == 'x'
                || *c == 'X'
                || *c == 'b'
                || *c == 'B'
                || *c == 'o'
                || *c == 'O'
        })
        .collect();
    if body.contains('.')
        || ((body.contains('e') || body.contains('E'))
            && !body.starts_with("0x")
            && !body.starts_with("0X"))
    {
        let flt_clean: String = body
            .chars()
            .filter(|c| *c != '_' && !matches!(c, 'f' | 'F' | 'd' | 'D' | 'm' | 'M'))
            .collect();
        let v: f64 = flt_clean
            .parse()
            .map_err(|e| format!("bad F# float '{t}': {e}"))?;
        return Ok(TypedExpr::float(float_lit(if neg { -v } else { v })));
    }
    let int_clean: String = clean
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .to_owned();
    let v = if let Some(h) = int_clean
        .strip_prefix("0x")
        .or_else(|| int_clean.strip_prefix("0X"))
    {
        i64::from_str_radix(h, 16).map_err(|e| format!("bad F# hex '{t}': {e}"))?
    } else if let Some(o) = int_clean
        .strip_prefix("0o")
        .or_else(|| int_clean.strip_prefix("0O"))
    {
        i64::from_str_radix(o, 8).map_err(|e| format!("bad F# oct '{t}': {e}"))?
    } else if let Some(b) = int_clean
        .strip_prefix("0b")
        .or_else(|| int_clean.strip_prefix("0B"))
    {
        i64::from_str_radix(b, 2).map_err(|e| format!("bad F# bin '{t}': {e}"))?
    } else {
        int_clean
            .parse::<i64>()
            .map_err(|e| format!("bad F# int '{t}': {e}"))?
    };
    Ok(TypedExpr::scalar(int(if neg { -v } else { v })))
}

fn find_first_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for c in &n.children {
        if let Some(hit) = find_first_token_kind(c, kind) {
            return Some(hit);
        }
    }
    None
}

fn is_fn_binding(b: &CstNode) -> bool {
    b.child_rule("HeadPattern")
        .and_then(|hp| hp.find_first("PatternApp"))
        .and_then(|pa| pa.child_rule("PatternHead"))
        .is_some()
}

/// A type whose members have bodies (methods, properties, constructors, `let`/`do`)
/// is unsupported; abstract members and `val` fields are signatures (ADR 0051).
fn ensure_no_member_bodies(tds: &CstNode) -> Result<(), String> {
    let has_body = |md: &&CstNode| {
        ["Block", "BlockAt", "TypedExpr", "LetAt"]
            .iter()
            .any(|k| md.find_first(k).is_some())
    };
    match tds
        .find_all("TypeDefn")
        .into_iter()
        .find(|td| td.find_all("MemberDefn").iter().any(has_body))
    {
        Some(td) => Err(unsupported_declaration(td)),
        None => Ok(()),
    }
}

#[allow(clippy::type_complexity)]
fn parse_binding_head(b: &CstNode) -> Option<(String, Vec<(String, bool, bool)>, bool, bool)> {
    let has_entry = b
        .child_rule("Attributes")
        .is_some_and(|a| a.collect_text().contains("EntryPoint"));
    let hp = b.child_rule("HeadPattern")?;
    let p_typed = hp.find_first("PatternTyped")?;
    let ret_f = p_typed
        .child_rule("TypeWithConstraints")
        .is_some_and(|twc| is_float_ty(&twc.collect_text()));

    let p_app = hp.find_first("PatternApp")?;
    if let Some(ph) = p_app.child_rule("PatternHead") {
        let name = ph.collect_text().trim().to_owned();
        let mut params = Vec::new();
        for ap in p_app.child_rules("AtomicPattern") {
            let txt = ap.collect_text();
            let tr = txt.trim();
            if tr == "()" {
                params.push(("_unit".to_owned(), false, false));
            } else if tr == "_" {
                params.push(("_".to_owned(), false, false));
            } else if let Some(inner_pt) = ap.find_first("PatternTyped") {
                let pname = inner_pt
                    .child_rule("PatternCons")
                    .map(|pc| pc.collect_text().trim().to_owned())
                    .unwrap_or_else(|| "_".to_owned());
                let ty = inner_pt
                    .child_rule("TypeWithConstraints")
                    .map(|t| t.collect_text())
                    .unwrap_or_default();
                params.push((pname, is_float_ty(&ty), ty.contains("[]")));
            } else if let Some(tok) = find_first_token_kind(ap, "IdentText") {
                params.push((tok.text.clone(), false, false));
            } else {
                params.push(("_".to_owned(), false, false));
            }
        }
        return Some((name, params, ret_f, has_entry));
    }

    // 0-arg top-level value binding like `let x = ...`
    if let Some(ap) = p_app.child_rule("AtomicPattern")
        && let Some(tok) = find_first_token_kind(ap, "IdentText")
    {
        return Some((tok.text.clone(), Vec::new(), ret_f, has_entry));
    }
    None
}

fn is_float_ty(ty: &str) -> bool {
    let t = ty.trim();
    t == "float" || t == "double" || t == "float32" || t == "single"
}

fn atomic_base_ident(ac: &CstNode) -> Option<String> {
    find_first_token_kind(ac, "IdentText").map(|t| t.text.clone())
}

fn atomic_simple_path(at: &CstNode) -> Option<Vec<String>> {
    let ac = at.child_rule("AtomCore")?;
    let base = atomic_base_ident(ac)?;
    let mut parts = vec![base];
    for pf in at.child_rules("PostFix") {
        if pf.child_rule("TypeArgsAdj").is_some() {
            continue;
        }
        let dt = pf.child_rule("DotTarget")?;
        parts.push(dot_target_name(dt));
    }
    Some(parts)
}

fn dot_target_name(dt: &CstNode) -> String {
    find_first_token_kind(dt, "IdentText")
        .map(|t| t.text.clone())
        .unwrap_or_else(|| dt.collect_text().trim().to_owned())
}
