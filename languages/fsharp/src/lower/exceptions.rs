//! The exceptions of F# (ADR 0317). The value of an exception of .NET holds the name of its type
//! and its message. That of `exception E of ...` holds the name, the function that writes the
//! message, and the fields as the case of a union.

use super::operators::undetermined;
use super::{
    LowerCtx, TAG_DECLARED, TAG_EXCEPTION, TypedExpr, case_expr, error_at, find_first_token_kind,
    tuple_ctor_for_len, unsupported_declaration,
};
use crate::typeck::{EXN, STRING, UNIT, tuple};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendExpr, FrontendFunc, FrontendHostEffect, FrontendValType, PrimOp as P,
};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, host_call, if_else, int, let_in, make_con, p1, p2, rt_host_effect,
    rt_putstr, simple_fn, str_lit, throw_expr, try_catch, unit, unsupported as stop, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

pub(super) const ROOT: &str = "System.Exception";
pub(super) const ARGUMENT: &str = "System.ArgumentException";
pub(super) const OUT_OF_RANGE: &str = "System.ArgumentOutOfRangeException";
pub(super) const DIVIDE_BY_ZERO: &str = "System.DivideByZeroException";
pub(super) const FORMAT: &str = "System.FormatException";
pub(super) const NULL_REFERENCE: &str = "System.NullReferenceException";
pub(super) const INVALID_CAST: &str = "System.InvalidCastException";
pub(super) const MATCH_FAILURE: &str = "Microsoft.FSharp.Core.MatchFailureException";
pub(super) const OVERFLOW: &str = "System.OverflowException";
pub(super) const TYPE_INITIALIZATION: &str = "System.TypeInitializationException";

/// The types that the program can name or raise: the name, the base, and the message without
/// arguments.
const TYPES: &[(&str, &str, &str)] = &[
    (ROOT, "", "Exception of type 'System.Exception' was thrown."),
    ("System.SystemException", ROOT, "System error."),
    (
        ARGUMENT,
        "System.SystemException",
        "Value does not fall within the expected range.",
    ),
    (
        "System.ArgumentNullException",
        ARGUMENT,
        "Value cannot be null.",
    ),
    (
        OUT_OF_RANGE,
        ARGUMENT,
        "Specified argument was out of the range of valid values.",
    ),
    (
        "System.ArithmeticException",
        "System.SystemException",
        "Overflow or underflow in the arithmetic operation.",
    ),
    (
        DIVIDE_BY_ZERO,
        "System.ArithmeticException",
        "Attempted to divide by zero.",
    ),
    (
        OVERFLOW,
        "System.ArithmeticException",
        "Arithmetic operation resulted in an overflow.",
    ),
    (
        FORMAT,
        "System.SystemException",
        "One of the identified items was in an invalid format.",
    ),
    (
        "System.IndexOutOfRangeException",
        "System.SystemException",
        "Index was outside the bounds of the array.",
    ),
    (
        INVALID_CAST,
        "System.SystemException",
        "Specified cast is not valid.",
    ),
    (
        "System.NotSupportedException",
        "System.SystemException",
        "Specified method is not supported.",
    ),
    (
        "System.InvalidOperationException",
        "System.SystemException",
        "Operation is not valid due to the current state of the object.",
    ),
    (
        NULL_REFERENCE,
        "System.SystemException",
        "Object reference not set to an instance of an object.",
    ),
    (
        "System.Collections.Generic.KeyNotFoundException",
        "System.SystemException",
        "The given key was not present in the dictionary.",
    ),
    (
        TYPE_INITIALIZATION,
        "System.SystemException",
        "A type initializer threw an exception.",
    ),
    (MATCH_FAILURE, ROOT, "The match cases were incomplete"),
];

/// The full name of the type of exceptions that `path` names, when no type of the inputs has the
/// name.
pub(crate) fn exception_type(path: &[String]) -> Option<&'static str> {
    let text = path.join(".");
    let names = TYPES.iter().map(|(name, ..)| *name);
    let is_named =
        |name: &str| name == text || name.rsplit('.').next().is_some_and(|short| short == text);
    match text.as_str() {
        "exn" => Some(ROOT),
        "FSharp.Core.MatchFailureException" => Some(MATCH_FAILURE),
        _ => names.into_iter().find(|name| is_named(name)),
    }
}

/// Whether the exceptions of the type `name` are also of the type `base`.
fn is_derived(name: &str, base: &str) -> bool {
    name == base
        || TYPES
            .iter()
            .find(|(n, ..)| *n == name)
            .is_some_and(|(_, parent, _)| is_derived(parent, base))
}

/// An exception of the type `name` of .NET.
pub(super) fn exception(name: FrontendExpr, message: FrontendExpr) -> FrontendExpr {
    make_con(TAG_EXCEPTION, "_Exception", vec![name, message])
}

/// Raise an exception of the type `name`.
pub(super) fn raise(name: &str, message: FrontendExpr) -> FrontendExpr {
    throw_expr(exception(str_lit(name), message))
}

/// `of_type` for an exception of .NET, and `declared` for one that the inputs declare. Their
/// variables are `_name`, `_message` and, for a declared exception, `_fields`.
/// `other` is for a value that may be no exception.
fn by_kind(
    e: FrontendExpr,
    of_type: FrontendExpr,
    declared: FrontendExpr,
    other: Option<FrontendExpr>,
) -> FrontendExpr {
    let alt = |tag, ctor_name: &str, names: &[&str], body| FrontendAlt {
        tag,
        ctor_name: ctor_name.to_owned(),
        bindings: names.iter().map(|&n| n.to_owned()).collect(),
        body,
    };
    let declared = alt(
        TAG_DECLARED,
        "_Declared",
        &["_name", "_message", "_fields"],
        declared,
    );
    let of_type = alt(TAG_EXCEPTION, "_Exception", &["_name", "_message"], of_type);
    case_expr(e, vec![of_type, declared], other)
}

pub(super) fn message(e: FrontendExpr) -> FrontendExpr {
    let text = call_closure(var("_message"), vec![unit()]);
    by_kind(e, var("_message"), text, None)
}

pub(super) fn type_name(e: FrontendExpr) -> FrontendExpr {
    by_kind(e, var("_name"), var("_name"), None)
}

/// The pattern `Failure message`, which takes only the exceptions of `failwith`.
pub(super) fn failure(message: Pat) -> Pat {
    Pat::Con {
        ctor: "_Exception".to_owned(),
        tag: TAG_EXCEPTION,
        args: vec![Pat::Str(ROOT.to_owned()), message],
    }
}

/// The pattern of the case `ctor` of a union, or of an exception that the inputs declare.
pub(super) fn case(ctor: String, tag: u32, args: Vec<Pat>) -> Pat {
    let is_exception = is_declared(&ctor);
    let fields = Pat::Con { ctor, tag, args };
    if !is_exception {
        return fields;
    }
    Pat::Con {
        ctor: "_Declared".to_owned(),
        tag: TAG_DECLARED,
        args: vec![Pat::Wild, Pat::Wild, fields],
    }
}

/// The name in the symbols of an exception that the inputs declare.
pub(crate) fn exception_name(name: &str) -> String {
    format!("__Exception_{name}")
}

/// Whether `symbol` is that of a declared exception.
pub(super) fn is_declared(symbol: &str) -> bool {
    // A symbol writes `_u` for each `_` of a name.
    symbol.contains("_u_uException_u")
}

/// The effect that writes the bytes of a string to a descriptor.
pub(super) fn write_effect() -> FrontendHostEffect {
    let params = [
        FrontendValType::Scalar,
        FrontendValType::HeapPtr,
        FrontendValType::Scalar,
    ];
    rt_host_effect("rt_hput_bytes", &params)
}

/// `mimoid_entry`: run `body`, whose value is the exit code. An exception that nothing takes ends the program like .NET, which
/// writes the type and the message, and stops with the code of `SIGABRT`.
pub(super) fn entry(name: &str, body: FrontendExpr) -> FrontendFunc {
    let append = |x, y| p2(P::Append, x, y);
    let shown = append(append(str_lit(": "), var("_message")), str_lit("\n"));
    let is_empty = p2(P::Eq, p1(P::StrLen, var("_message")), int(0));
    let shown = if_else(is_empty, str_lit("\n"), shown);
    let head = append(
        str_lit("Unhandled exception. "),
        type_name(var("_uncaught")),
    );
    let length = p1(P::BytesLen, var("_text"));
    let write = host_call(None, "rt_hput_bytes", vec![int(2), var("_text"), length]);
    let ending = let_in(
        "_message",
        message(var("_uncaught")),
        let_in("_text", append(head, shown), let_in("_w", write, int(134))),
    );
    let body = try_catch(body, "_uncaught", ending);
    let mut entry = simple_fn(name, true, Vec::new(), body);
    entry.ret_type = FrontendValType::Scalar;
    entry
}

impl LowerCtx {
    /// The type of exceptions that `path` names in this module.
    pub(super) fn exception_named(&self, path: &[String]) -> Option<&'static str> {
        exception_type(path).filter(|_| self.lookup_type_info(&path.join(".")).is_none())
    }

    /// The function that tells whether an exception is of the type `name`, or `None` when all of
    /// them are.
    pub(super) fn exception_test(&mut self, name: &'static str) -> Option<String> {
        if name == ROOT {
            return None;
        }
        let part = format!("is_{}", name.replace('.', "_"));
        Some(self.runtime(&part, |ctx, function| {
            let names = TYPES.iter().map(|(n, ..)| *n);
            let body =
                names
                    .filter(|n| is_derived(n, name))
                    .fold(bool_lit(false), |rest, derived| {
                        let is_it = p2(P::StrEq, var("_type"), str_lit(derived));
                        if_else(is_it, bool_lit(true), rest)
                    });
            let body = let_in("_type", type_name(var("x")), body);
            ctx.define(function, &["x"], body);
        }))
    }

    /// The constructor of the type `name` of .NET applied to `args`.
    pub(super) fn new_exception(
        &mut self,
        node: &CstNode,
        name: &'static str,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let unsupported = || {
            let why = format!("unsupported arguments of the constructor of `{name}`");
            error_at(node, &why)
        };
        // Its constructor takes the name of a type and another exception.
        if name == TYPE_INITIALIZATION {
            return Err(unsupported());
        }
        let default = TYPES
            .iter()
            .find(|(n, ..)| *n == name)
            .map_or("", |(.., text)| text);
        let argument = match <[TypedExpr; 1]>::try_from(args) {
            Ok([argument]) => argument,
            Err(none) if none.is_empty() => TypedExpr::scalar(unit()).of_type(&Ty::con(UNIT)),
            Err(_) => return Err(unsupported()),
        };
        let ty = argument
            .ty
            .clone()
            .ok_or_else(|| error_at(node, &undetermined("new")))?;
        let takes_parameter = [OUT_OF_RANGE, "System.ArgumentNullException"].contains(&name);
        let with_parameter = |ctx: &mut Self, message, parameter| {
            let f = ctx.parameter_message();
            app(f, vec![message, parameter])
        };
        let strings = tuple(vec![Ty::con(STRING), Ty::con(STRING)]);
        let made = if ty == Ty::con(UNIT) {
            exception(str_lit(name), str_lit(default))
        } else if ty == Ty::con(STRING) && takes_parameter {
            let message = with_parameter(self, str_lit(default), argument.expr);
            exception(str_lit(name), message)
        } else if ty == Ty::con(STRING) {
            exception(str_lit(name), argument.expr)
        } else if ty == strings && is_derived(name, ARGUMENT) {
            let pair = self.fresh.fresh("_pair");
            let first = self.extract_tuple_elem(var(&pair), 0).expr;
            let second = self.extract_tuple_elem(var(&pair), 1).expr;
            let message = if takes_parameter {
                with_parameter(self, second, first)
            } else {
                with_parameter(self, first, second)
            };
            let made = exception(str_lit(name), message);
            let_in(pair, argument.expr, made)
        } else {
            return Err(unsupported());
        };
        Ok(TypedExpr::scalar(made).of_type(&Ty::con(EXN)))
    }

    /// The function that adds the name of a parameter to a message.
    fn parameter_message(&mut self) -> String {
        self.runtime("parameter", |ctx, name| {
            let append = |x, y| p2(P::Append, x, y);
            let head = append(var("message"), str_lit(" (Parameter '"));
            let shown = append(append(head, var("parameter")), str_lit("')"));
            let is_empty = p2(P::Eq, p1(P::StrLen, var("parameter")), int(0));
            let body = if_else(is_empty, var("message"), shown);
            ctx.define(name, &["message", "parameter"], body);
        })
    }

    /// `raise e`
    pub(super) fn raise_value(
        &mut self,
        node: &CstNode,
        e: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let error = match &e.ty {
            Some(ty) if *ty == Ty::con(EXN) => e.expr,
            Some(ty) => {
                let why = format!("unsupported `raise` of the type `{ty}`");
                return Err(error_at(node, &why));
            }
            None => {
                let place = str_lit(self.place_text(node));
                app(self.checked_exception(), vec![e.expr, place])
            }
        };
        Ok(TypedExpr::scalar(throw_expr(error)))
    }

    /// The function that returns a value of an unknown type when it is an exception. The program
    /// stops at `place` otherwise.
    fn checked_exception(&mut self) -> String {
        self.runtime("exception", |ctx, name| {
            let mut other = || {
                let why = stop(&mut ctx.fresh, "cannot raise this value");
                let_in("_place", rt_putstr(var("place")), why)
            };
            let (small, boxed) = (other(), other());
            let kind = by_kind(var("x"), var("x"), var("x"), Some(boxed));
            let body = if_else(p1(P::ExactIsSmall, var("x")), small, kind);
            ctx.define(name, &["x", "place"], body);
        })
    }

    /// Register `exception E of ...`: its fields are the case of a union of their own.
    pub(super) fn register_exception(&mut self, ed: &CstNode) {
        let Some(name) = find_first_token_kind(ed, "IdentText").map(|t| t.text.clone()) else {
            return;
        };
        let arity = ed
            .child_rule("UnionFields")
            .map_or(0, |f| f.child_rules("UnionField").len());
        let sym = self.top_sym(&exception_name(&name));
        let tag = self.ctors.borrow_mut().get_or_register(&sym, arity);
        if super::is_private(ed) {
            self.private_names.insert(name.clone());
        }
        let start = ed.span.start.offset;
        self.declare_case(name.clone(), start, start, (sym.clone(), tag, arity));
        if let Some(members) = ed.child_rule("MembersAt") {
            let exc_tname = self.module_path.child(&exception_name(&name)).dotted();
            self.register_exception_members(&exc_tname, &sym, tag, arity, members);
        }
    }

    /// The declared exception of the function `symbol` for `args`: its fields, or one tuple of
    /// them.
    pub(super) fn declared_exception(
        &mut self,
        symbol: String,
        arity: usize,
        args: Vec<FrontendExpr>,
    ) -> TypedExpr {
        let made = match <[FrontendExpr; 1]>::try_from(args) {
            Ok([fields]) if arity > 1 => {
                let items = self.fresh.fresh("_items");
                let names: Vec<String> = (0..arity).map(|_| self.fresh.fresh("_item")).collect();
                let (tag, ctor_name) = tuple_ctor_for_len(arity, &mut self.ctors.borrow_mut());
                let alt = FrontendAlt {
                    tag,
                    ctor_name,
                    bindings: names.clone(),
                    body: app(symbol, names.iter().map(var).collect()),
                };
                let_in(&items, fields, case_expr(var(&items), vec![alt], None))
            }
            Ok([field]) => app(symbol, vec![field]),
            Err(args) => app(symbol, args),
        };
        TypedExpr::scalar(made).of_type(&Ty::con(EXN))
    }

    /// The function that makes an exception of `exception E of ...`.
    pub(super) fn lower_exception_defn(&mut self, ed: &CstNode) -> Result<(), String> {
        let unsupported = || unsupported_declaration(ed);
        if ed.child_rule("LongIdent").is_some() {
            return Err(unsupported());
        }
        let name = find_first_token_kind(ed, "IdentText").ok_or_else(unsupported)?;
        let name = name.text.clone();
        let (sym, tag, arity) = self
            .known_ctors
            .get(&name)
            .cloned()
            .ok_or_else(unsupported)?;
        let path = self.module_path.child(&exception_name(&name)).dotted();
        let message_override = if let Some(members) = ed.child_rule("MembersAt") {
            self.lower_exception_members(ed, &path, &sym, tag, arity, members)?
        } else {
            None
        };
        let params: Vec<String> = (0..arity).map(|i| format!("_field{i}")).collect();
        let fields = make_con(tag, sym.clone(), params.iter().map(var).collect());
        let case = TypedExpr::scalar(var("_case")).of_type(&Ty::con(&path));
        let text = match message_override {
            Some(msg_sym) => app(msg_sym, vec![var("_case")]),
            None => self
                .structured_text(case, true, true)
                .map_err(|why| error_at(ed, &why))?,
        };
        let scope = BTreeSet::from(["_case".to_owned()]);
        let text = self.lift_closure(vec!["__unit".to_owned()], text, &scope);
        let name = str_lit(self.runtime_name(&name));
        let made = make_con(TAG_DECLARED, "_Declared", vec![name, text, var("_case")]);
        let body = let_in("_case", fields, made);
        self.funcs
            .borrow_mut()
            .push(simple_fn(sym, true, params, body));
        Ok(())
    }

    /// The name that .NET gives the type `name` of this module.
    pub(crate) fn runtime_name(&self, name: &str) -> String {
        let (namespace, modules) = self
            .module_path
            .0
            .split_at(self.namespace_len.min(self.module_path.0.len()));
        let nested: Vec<&str> = modules
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(name))
            .collect();
        let nested = nested.join("+");
        if namespace.is_empty() {
            nested
        } else {
            format!("{}.{nested}", namespace.join("."))
        }
    }
}
