//! Exceptions and patterns with a class (ADR 0305, 3 and 5).

use super::{LowerCtx, ScalaClassMeta};
use crate::classes::{
    ClassKind, VT_IS, VT_UNCAUGHT, is_throwable, jvm_package, linearized_ancestors,
    parent_constr_apps, vt_call, vt_call_or, vt_key_method,
};
use crate::runtime::is_null;
use crate::typeck::infer::{ALWAYS, NOT_NULL};
use crate::typeck::parse_type_text;
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, clean_sym, ctor_hash, host_call, if_else, int, let_in, make_con,
    make_mimoid_entry, prim, simple_fn, str_lit, throw_expr, try_catch, var,
};
use mimoid_lang_common::names::{NameKind, derived_symbol, qualified_symbol, symbol_name};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The method of the standard exceptions that gives their message.
pub(super) const GET_MESSAGE: &str = "getMessage";

fn concrete_method(meta: &ScalaClassMeta, name: &str) -> bool {
    meta.methods
        .iter()
        .any(|m| m.name == name && !m.is_abstract)
}

/// The path of a class type, without its type arguments. A refinement, a function, a union and
/// an intersection have none.
fn class_path(ty: &CstNode) -> Option<Vec<String>> {
    let text = ty.collect_text();
    let text = text.trim();
    let path = match text.split_once('[') {
        Some((path, args)) => {
            let mut depth = 1;
            let end = args.find(|c| {
                depth += match c {
                    '[' => 1,
                    ']' => -1,
                    _ => 0,
                };
                depth == 0
            })?;
            if end + 1 != args.len() {
                return None;
            }
            path
        }
        None => text,
    };
    let parts: Vec<String> = path.split('.').map(|p| p.trim().to_owned()).collect();
    parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then_some(parts)
}

impl LowerCtx {
    /// The class that a pattern `x: T` tests for. `None` for the types whose values do not carry
    /// their type yet (ADR 0305, 7).
    fn pattern_class(&self, ty: &CstNode) -> Option<String> {
        let parts = class_path(ty)?;
        if parts.len() == 1 && self.current_type_params.contains(&parts[0]) {
            return None;
        }
        let class = self
            .resolve_class_by_parts(&parts)
            .or_else(|| self.library_exception(&parts))?;
        self.tells_type(&class).then_some(class)
    }

    /// Whether a value of `class` tells its class when the program runs.
    pub(crate) fn tells_type(&self, class: &str) -> bool {
        let kind = self.class_metas.get(class).map(|m| m.kind);
        match kind {
            None | Some(ClassKind::Object) => false,
            Some(ClassKind::CaseClass | ClassKind::Enum) => !super::is_library_class(class),
            // `Any` and `Product` have values that are not instances.
            Some(ClassKind::Class | ClassKind::Trait) => {
                !class.starts_with("scala__") || is_throwable(class, &self.class_metas)
            }
        }
    }

    /// `x: T`, or `None` if the lowering cannot test for `T`.
    pub(super) fn lower_typed_pattern(
        &mut self,
        p1: &CstNode,
        ty: &CstNode,
    ) -> Result<Option<Pat>, String> {
        let unboxed = self.unboxed_type(ty);
        let class = self.pattern_class(ty);
        let test = match self.type_at(ty) {
            Some(Ty::Con(test)) if [ALWAYS, NOT_NULL].contains(&test.as_str()) => {
                Some(test.clone())
            }
            _ => None,
        };
        if class.is_none() && test.is_none() && unboxed.is_none() {
            return Ok(None);
        }
        let inner = if let Some(v) = p1.child_rule("PatVar") {
            match v.collect_text().trim() {
                "_" => Pat::Wild, // default: `_`
                name => Pat::Var(name.to_owned()),
            }
        } else if let Some(p2) = p1.child_rule("Pattern2") {
            self.lower_pattern2(p2)?
        } else {
            return Ok(None);
        };
        if let Some(of) = unboxed {
            return Ok(Some(self.unboxed_pattern(ty, &of, inner)));
        }
        let value = self.fresh.fresh("_tv");
        let test = match class {
            Some(class) => self.instance_test(&value, &class),
            None if test.as_deref() == Some(ALWAYS) => return Ok(Some(inner)),
            // The type of the value is the one of the pattern, which `null` does not match.
            None => if_else(is_null(&value), bool_lit(false), bool_lit(true)), // default: `null`
        };
        let name = self.fresh.fresh("_is");
        self.funcs.push(simple_fn(&name, false, vec![value], test));
        Ok(Some(Pat::Test(name, Box::new(inner))))
    }

    /// The variables of `pattern` that have a class.
    pub(super) fn typed_pattern_vars(&self, pattern: &CstNode, out: &mut Vec<(String, String)>) {
        if pattern.kind == "Pattern1"
            && let Some(name) = pattern.child_rule("PatVar")
            && let Some(ty) = pattern.child_rule("RefinedType")
            && let Some(class) = self.pattern_class(ty)
        {
            out.push((name.collect_text().trim().to_owned(), class));
        }
        for child in pattern.children.iter().filter(|c| !c.is_token) {
            self.typed_pattern_vars(child, out);
        }
    }

    /// Whether the variable `value` holds an instance of `class` or of a class that extends it.
    pub(super) fn instance_test(&mut self, value: &str, class: &str) -> FrontendExpr {
        let metas = self.class_metas.clone();
        let mut alts = Vec::new();
        for meta in metas.values() {
            if !matches!(meta.kind, ClassKind::CaseClass | ClassKind::Enum)
                || !linearized_ancestors(&meta.symbol, &metas).contains(&class.to_owned())
            {
                continue;
            }
            let ctors = match meta.kind {
                ClassKind::Enum => meta.enum_cases.clone(),
                _ => {
                    let (tag, arity) = self.con_shape(meta);
                    vec![(meta.symbol.clone(), tag, arity)]
                }
            };
            for (ctor_name, tag, arity) in ctors {
                alts.push(FrontendAlt {
                    tag,
                    ctor_name,
                    bindings: (0..arity).map(|_| self.fresh.fresh("_f")).collect(),
                    body: bool_lit(true),
                });
            }
        }
        vt_call_or(
            var(value),
            VT_IS,
            vec![int(i64::from(ctor_hash(class)))],
            alts,
            bool_lit(false), // default: a value of another type
            &mut self.fresh,
        )
    }

    /// The tag and the number of the fields of a `case class`, known to this module from now on.
    fn con_shape(&mut self, meta: &ScalaClassMeta) -> (u32, usize) {
        if let Some(shape) = self.ctors.ctors.get(&meta.symbol) {
            return *shape;
        }
        let exported = self.env.modules.values().flat_map(|m| &m.names);
        let shape = exported
            .filter(|n| n.symbol == meta.symbol)
            .find_map(|n| match n.kind {
                NameKind::Constructor { tag, arity } => Some((tag, arity)),
                _ => None,
            })
            .unwrap_or_else(|| (ctor_hash(&meta.symbol), meta.ctor_params.len()));
        let shape = (shape.0, self.con_arity(&meta.symbol, shape.1));
        self.ctors.register_fixed(&meta.symbol, shape.0, shape.1);
        shape
    }

    /// The method of an instance for [`VT_IS`]: whether its class is the argument or extends it.
    pub(super) fn is_method(&mut self, lin: &[String]) -> FrontendExpr {
        let this = self.fresh.fresh("_t");
        let class = self.fresh.fresh("_c");
        let body = lin.iter().fold(
            bool_lit(false), // default: a class that this one does not extend
            |rest, c| {
                let same = prim(PrimOp::Eq, vec![var(&class), int(i64::from(ctor_hash(c)))]);
                if_else(same, bool_lit(true), rest)
            },
        );
        self.lift_closure(vec![this, class], body, &BTreeSet::new())
    }

    /// The method of an exception for [`VT_UNCAUGHT`]: the text that `toString` gives in Scala.
    pub(super) fn uncaught_method(&mut self, sym: &str, lin: &[String]) -> Option<FrontendExpr> {
        if !is_throwable(sym, &self.class_metas) {
            return None;
        }
        let this = self.fresh.fresh("_t");
        let mut metas = lin.iter().filter_map(|c| self.class_metas.get(c));
        let own_text = metas.any(|m| concrete_method(m, "toString"));
        let method = if own_text { "toString" } else { GET_MESSAGE };
        let text = vt_call(
            var(&this),
            vt_key_method(method),
            Vec::new(),
            Vec::new(),
            &mut self.fresh,
        );
        let body = if own_text {
            text
        } else {
            self.exception_text(sym, text)
        };
        Some(self.lift_closure(vec![this], body, &BTreeSet::new()))
    }

    /// The full name of the class, and the message if it is not `null`.
    fn exception_text(&mut self, sym: &str, message: FrontendExpr) -> FrontendExpr {
        let name = self.jvm_name(sym);
        let m = self.fresh.fresh("_m");
        let text = prim(PrimOp::Append, vec![str_lit(format!("{name}: ")), var(&m)]);
        let_in(&m, message, if_else(is_null(&m), str_lit(name), text))
    }

    /// The name of a class of the module being lowered on the Java virtual machine.
    fn jvm_name(&self, sym: &str) -> String {
        if is_throwable(sym, &self.class_metas)
            && let Some(name) = sym.strip_prefix("scala__")
        {
            return format!("{}.{name}", jvm_package(name));
        }
        let simple = sym
            .strip_prefix(&qualified_symbol(&self.module_path, ""))
            // The symbol of an anonymous class is derived (ADR 0281).
            .filter(|part| !part.starts_with('1'))
            .map_or_else(|| "$anon$1".to_owned(), symbol_name);
        let mut name = String::new();
        for scope in &self.scopes {
            if scope.package {
                name = scope.path.dotted();
                if !name.is_empty() {
                    name.push('.');
                }
            } else if let Some(object) = scope.path.0.last() {
                name.push_str(object);
                name.push('$');
            }
        }
        name + &simple
    }

    /// The functions that give the message and the text of a `case class` that is an exception.
    /// Its value has only its own fields, so they make the exception that it extends.
    pub(super) fn lower_throwable_case_class(
        &mut self,
        meta: &ScalaClassMeta,
        cd: &CstNode,
    ) -> Result<(), String> {
        if !is_throwable(&meta.symbol, &self.class_metas) {
            return Ok(());
        }
        let this = self.fresh.fresh("_this");
        if !concrete_method(meta, GET_MESSAGE) {
            let (tag, arity) = self.con_shape(meta);
            let mut env = BTreeMap::new();
            let mut scope = BTreeSet::from([this.clone()]);
            let mut bindings = Vec::with_capacity(arity);
            for (f, cell) in super::cases::layout(meta).map_or_else(Vec::new, |l| l.fields) {
                let field = self.fresh.fresh(&format!("_{}", clean_sym(&f.name)));
                scope.insert(field.clone());
                if let Some(ty) = self.library_ty(parse_type_text(&f.ty, &BTreeSet::new())) {
                    self.var_tys.insert(field.clone(), ty);
                }
                let binding = self.field_binding(&f, cell, &field);
                env.insert(f.name, binding);
                bindings.push(field);
            }
            let mut message = None;
            for (ca, parts) in parent_constr_apps(cd) {
                if let Some(psym) = self.parent_class(&parts)
                    && let Some(parent) = self.class_metas.get(&psym).cloned()
                    && parent.kind == ClassKind::Class
                {
                    let new = format!("{psym}__new");
                    let made = self.parent_ctor_call(ca, &parent, new, Vec::new(), &env, &scope)?;
                    message = Some(vt_call(
                        made,
                        vt_key_method(GET_MESSAGE),
                        Vec::new(),
                        Vec::new(),
                        &mut self.fresh,
                    ));
                    break;
                }
            }
            let alt = FrontendAlt {
                tag,
                ctor_name: meta.symbol.clone(),
                bindings,
                body: message.unwrap_or_else(|| int(0)), // default: the message `null`
            };
            self.funcs.push(simple_fn(
                message_function(meta),
                true,
                vec![this.clone()],
                case_expr(var(&this), vec![alt], None),
            ));
        }
        let text = if concrete_method(meta, "toString") {
            app(format!("{}__toString", meta.symbol), vec![var(&this)])
        } else {
            let message = app(message_function(meta), vec![var(&this)]);
            self.exception_text(&meta.symbol, message)
        };
        self.funcs.push(simple_fn(
            derived_symbol(&meta.symbol, "uncaught"),
            true,
            vec![this],
            text,
        ));
        Ok(())
    }

    /// The alternatives that call the function `name` of each `case class` that is an exception.
    fn case_class_exceptions(
        &mut self,
        name: impl Fn(&ScalaClassMeta) -> String,
    ) -> Vec<FrontendAlt> {
        let metas = self.class_metas.clone();
        let mut alts = Vec::new();
        for meta in metas.values() {
            if meta.kind != ClassKind::CaseClass || !is_throwable(&meta.symbol, &metas) {
                continue;
            }
            let (tag, arity) = self.con_shape(meta);
            let bindings: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_f")).collect();
            let value = make_con(tag, &meta.symbol, bindings.iter().map(var).collect());
            alts.push(FrontendAlt {
                tag,
                ctor_name: meta.symbol.clone(),
                bindings,
                body: app(name(meta), vec![value]),
            });
        }
        alts
    }

    /// The alternatives of `getMessage` for the exceptions that are not instances.
    pub(super) fn message_alts(&mut self) -> Vec<FrontendAlt> {
        self.case_class_exceptions(message_function)
    }

    /// The entry of a program. An exception that nothing catches is written to the standard
    /// error, and the exit code is 1.
    pub(super) fn entry(&mut self, target: &str) -> FrontendFunc {
        let mut entry = make_mimoid_entry(target);
        let mut others = self.case_class_exceptions(|m| derived_symbol(&m.symbol, "uncaught"));
        others.push(self.uncaught_leave());
        let text = vt_call_or(
            var("_uncaught"),
            VT_UNCAUGHT,
            Vec::new(),
            others,
            throw_expr(var("_uncaught")),
            &mut self.fresh,
        );
        let line = [
            str_lit("Exception in thread \"main\" "),
            text,
            str_lit("\n"),
        ]
        .into_iter()
        .reduce(|a, b| prim(PrimOp::Append, vec![a, b]))
        .expect("three parts");
        let write = host_call(
            None,
            "rt_hput_bytes",
            vec![
                int(2),
                var("_line"),
                prim(PrimOp::BytesLen, vec![var("_line")]),
            ],
        );
        entry.body = try_catch(
            let_in(
                "_entry_res",
                app(target, Vec::new()),
                int(0), // default: the exit code of a program that ends
            ),
            "_uncaught",
            let_in(
                "_line",
                line,
                let_in("_written", write, int(1)), // default: the exit code
            ),
        );
        entry
    }
}

fn message_function(meta: &ScalaClassMeta) -> String {
    if concrete_method(meta, GET_MESSAGE) {
        format!("{}__{GET_MESSAGE}", meta.symbol)
    } else {
        derived_symbol(&meta.symbol, "message")
    }
}
