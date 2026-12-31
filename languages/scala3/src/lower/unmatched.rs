//! What runs when no `case` matches: `scala.MatchError` (ADR 0308).

use super::choose::{Relation, Shape};
use super::{LowerCtx, TAG_CONS, TAG_NIL, TypedExpr};
use crate::classes::{ClassKind, VT_CLASS, is_throwable, jvm_package, vt_call_or};
use crate::runtime::is_null;
use crate::typeck::infer::BIG_INT;
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::infer::DataCase;
use mimoid_lang_common::ir::{
    app, case_expr, if_else, let_in, prim, str_lit, throw_expr, try_catch, var,
};
use mimoid_lang_common::names::{ModulePath, NameKind, symbol_name};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

pub(super) const MATCH_ERROR: &str = "scala__MatchError";

/// A value that a pattern is compared with.
pub(super) struct Matched<'a> {
    pub var: &'a str,
    pub ty: Ty,
    /// The value is a tuple that the program writes there, whose class the types give.
    pub is_written_tuple: bool,
    /// What the message of a value of an unknown type points to.
    pub at: &'a CstNode,
}

fn append(parts: impl IntoIterator<Item = FrontendExpr>) -> FrontendExpr {
    parts
        .into_iter()
        .reduce(|a, b| prim(PrimOp::Append, vec![a, b]))
        .expect("a part")
}

/// The name of the class of a number, a Boolean value or a character in an object.
fn boxed(ty: &Ty) -> Option<&'static str> {
    Some(match ty.head_con()? {
        "Int" => "java.lang.Integer",
        "Long" => "java.lang.Long",
        "Short" => "java.lang.Short",
        "Byte" => "java.lang.Byte",
        "Double" => "java.lang.Double",
        "Float" => "java.lang.Float",
        "Char" => "java.lang.Character",
        "Boolean" => "java.lang.Boolean",
        _ => return None,
    })
}

/// The letter of a type for which Scala has its own classes of pairs.
fn specialized(ty: &Ty) -> Option<char> {
    Some(match ty.head_con()? {
        "Int" => 'I',
        "Long" => 'J',
        "Double" => 'D',
        "Char" => 'C',
        "Boolean" => 'Z',
        _ => return None,
    })
}

impl LowerCtx {
    /// Throw the exception of a `match`, a pattern or a function with cases that `matched` does
    /// not match. `scope` has the variable of the value.
    pub(super) fn match_error(
        &mut self,
        matched: &Matched<'_>,
        scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        throw_expr(self.new_match_error(matched, scope))
    }

    /// `new MatchError(value)`
    pub(super) fn made_match_error(
        &mut self,
        value: TypedExpr,
        at: &CstNode,
        scope: &BTreeSet<String>,
    ) -> TypedExpr {
        let v = self.fresh.fresh("_me");
        let mut scope = scope.clone();
        scope.insert(v.clone());
        let matched = Matched {
            var: &v,
            ty: value.known_type(),
            is_written_tuple: false, // default: the parameter is an `Any`
            at,
        };
        let made = self.new_match_error(&matched, &scope);
        TypedExpr::inst(let_in(&v, value.expr, made), MATCH_ERROR.to_owned())
    }

    /// Scala makes the message when the program reads it, so the exception holds a function.
    fn new_match_error(&mut self, matched: &Matched<'_>, scope: &BTreeSet<String>) -> FrontendExpr {
        let message = self.match_message(matched);
        let text = self.lift_closure(Vec::new(), message, scope);
        app(format!("{MATCH_ERROR}__new"), vec![text])
    }

    fn match_message(&mut self, matched: &Matched<'_>) -> FrontendExpr {
        let v = matched.var;
        let start = &matched.at.span.start;
        let unknown = format!(
            "{}:{}: cannot determine the type for `getMessage`",
            start.line, start.column
        );
        let value = TypedExpr {
            full: matched.ty.clone(),
            ..TypedExpr::scalar(var(v))
        };
        let Some(text) = self.known_text(&value) else {
            return self.stop(&unknown);
        };
        let class = self.class_name(matched, &unknown);
        if matched.ty == Ty::con("Null") {
            return str_lit("null");
        }
        if boxed(&matched.ty).is_some() || matched.ty == Ty::con("Unit") {
            return append([text, str_lit(" (of class "), class, str_lit(")")]);
        }
        let name = self.fresh.fresh("_cn");
        let ignored = self.fresh.fresh("_ex");
        let made = append([text, str_lit(" (of class "), var(&name), str_lit(")")]);
        let failed = append([str_lit("an instance of class "), var(&name)]);
        let message = let_in(&name, class, try_catch(made, ignored, failed));
        if_else(is_null(v), str_lit("null"), message)
    }

    /// The name of the class of a value whose text is known. A part that is not known stops the
    /// program with `unknown`.
    fn class_name(&mut self, matched: &Matched<'_>, unknown: &str) -> FrontendExpr {
        let ty = &matched.ty;
        if let Some(name) = boxed(ty) {
            return str_lit(name);
        }
        let head = ty.head_con().unwrap_or_default();
        match head {
            "String" => return str_lit("java.lang.String"),
            "Unit" => return str_lit("scala.runtime.BoxedUnit"),
            BIG_INT => return str_lit("scala.math.BigInt"),
            _ => {}
        }
        let (cases, instances) = match self.shape(Relation::Text, ty) {
            Some(Shape::List(_)) => {
                let alt = |tag, name: &str, bindings, class| FrontendAlt {
                    tag,
                    ctor_name: name.to_owned(),
                    bindings,
                    body: str_lit(class),
                };
                let fields = ["_h", "_t"].map(|n| self.fresh.fresh(n)).to_vec();
                let alts = vec![
                    alt(
                        TAG_NIL,
                        "Nil",
                        Vec::new(),
                        "scala.collection.immutable.Nil$",
                    ),
                    alt(
                        TAG_CONS,
                        "_Cons",
                        fields,
                        "scala.collection.immutable.$colon$colon",
                    ),
                ];
                return case_expr(var(matched.var), alts, None);
            }
            Some(Shape::Data { cases, instances }) => (cases, instances),
            _ => return self.stop(unknown),
        };
        let mut alts = Vec::new();
        for case in &cases {
            let name = match head {
                "Option" if case.fields.is_empty() => Some("scala.None$".to_owned()),
                "Option" => Some("scala.Some".to_owned()),
                _ if head.starts_with("_Tuple") => tuple_class(case, matched.is_written_tuple),
                _ => self.case_class(case),
            };
            let name = match name {
                Some(name) => str_lit(name),
                None => self.stop(unknown),
            };
            alts.push(self.alternative(case, |_, _| name));
        }
        if instances.is_empty() {
            return case_expr(var(matched.var), alts, None);
        }
        let stop = self.stop(unknown);
        vt_call_or(
            var(matched.var),
            VT_CLASS,
            Vec::new(),
            alts,
            stop,
            &mut self.fresh,
        )
    }

    /// The class of the values of a `case class` or of a `case` of an `enum`.
    fn case_class(&self, case: &DataCase) -> Option<String> {
        if self.class_metas.contains_key(&case.symbol) {
            return self.jvm_class(&case.symbol);
        }
        // The `case`s without parameters share classes that Scala numbers in the whole file.
        let owner = self.owner(case).filter(|_| !case.fields.is_empty())?;
        if ["scala__Either", "scala__Try"].contains(&owner.symbol.as_str()) {
            return Some(format!("scala.util.{}", case.name));
        }
        Some(format!("{}${}", self.jvm_class(&owner.symbol)?, case.name))
    }

    /// The method of the instances of `sym` for [`VT_CLASS`].
    pub(super) fn class_method(&mut self, sym: &str) -> FrontendExpr {
        let name = match self.jvm_class(sym) {
            Some(name) => str_lit(name),
            None => self.stop(" cannot determine the name of a class"),
        };
        let this = self.fresh.fresh("_t");
        self.lift_closure(vec![this], name, &BTreeSet::new())
    }

    /// The name of a class on the Java virtual machine, or `None` for a class whose name has a
    /// number or signs, and for the embedded classes that differ from those of Scala.
    fn jvm_class(&self, sym: &str) -> Option<String> {
        let meta = self.class_metas.get(sym)?;
        let real_sym = &meta.symbol;
        if let Some(name) = real_sym.strip_prefix("scala__") {
            return is_throwable(sym, &self.class_metas)
                .then(|| format!("{}.{name}", jvm_package(name)));
        }
        let name = symbol_name(real_sym);
        // The symbol of an anonymous class is derived (ADR 0281).
        let is_plain = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let path = &meta.module_path.0;
        if !is_plain(&name) || !path.iter().all(|p| is_plain(p)) {
            return None;
        }
        let mut out = String::new();
        for (i, part) in path.iter().enumerate() {
            out.push_str(part);
            let around = self.env.modules.get(&ModulePath(path[..i].to_vec()));
            let is_object = around.is_some_and(|m| {
                (m.names.iter()).any(|n| n.name == *part && matches!(n.kind, NameKind::Module))
            });
            out.push(if is_object { '$' } else { '.' });
        }
        out.push_str(&name);
        if meta.kind == ClassKind::Object {
            out.push('$');
        }
        Some(out)
    }
}

fn tuple_class(case: &DataCase, is_written: bool) -> Option<String> {
    let size = case.fields.len();
    let letters: Option<String> = case.fields.iter().map(|(_, t)| specialized(t)).collect();
    match letters.filter(|_| size == 2) {
        None => Some(format!("scala.Tuple{size}")),
        // Elsewhere a pair of these types can have either class.
        Some(letters) => is_written.then(|| format!("scala.Tuple2$mc{letters}$sp")),
    }
}
