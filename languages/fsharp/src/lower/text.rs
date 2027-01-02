//! The texts of values that depend on their types: `string`, `%O` and `%A` (ADR 0303).
//!
//! `string` and `%O` call `ToString` of .NET. `%A` lays a value out in lines, as `sformat.fs` of
//! FSharp.Core does: a field of a record has its own line, and every other line break is there
//! because the line would be longer than 80 characters. No line breaks of the second kind are made
//! here; the program stops instead.

use super::choose::{Case, Relation};
use super::exceptions::{self, message};
use super::integer::{is_exact, is_unsigned_64};
use super::iterate::{
    KIND_ARRAY, KIND_EMPTY, KIND_LIST, KIND_SEQUENCE, KIND_SET, KIND_STRING, KIND_UNKNOWN,
    sequence_function,
};
use super::operators::undetermined;
use super::{
    LowerCtx, TAG_CONS, TAG_ERROR, TAG_NIL, TAG_NONE, TAG_OK, TAG_SOME, TAG_TUPLE2, TAG_TUPLE3,
    TAG_TUPLE4, TAG_VALUE_NONE, TAG_VALUE_SOME, TypedExpr, error_at,
};
use crate::typeck::{
    ARRAY, BIGINT, BOOL, CHAR, FLOAT, FLOAT32, INT, LIST, OBJ, OPTION, REF, RESULT, SEQ, STRING,
    STRING_BUILDER, TEXT_READER, UNICODE_CATEGORY, UNIT, VALUE_OPTION, argument_of, is_integer,
    tuple, tuple_items,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::exact;
use mimoid_lang_common::infer::{Display, RuntimeKind, is_determined};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, float_lit, if_else, int, let_in, make_con, p1, p2, simple_fn,
    str_lit, unsupported, var,
};
use mimoid_lang_common::names::{LiteralValue, ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

/// The characters of a line of `%A`.
const LINE_WIDTH: i64 = 80;

/// `%A` writes `...` for what follows 10000 parts of a value. Every part has a character.
const MAX_LENGTH: i64 = 10_000;

/// The items of a map or a set that `%A` writes, and those of a collection that `string` writes.
const SHOWN_KEYED: i64 = 9;
const SHOWN_ITEMS: i64 = 3;

/// The items of a sequence that `%A` writes.
const SHOWN_SEQUENCE: i64 = 4;

/// The number of types that one text may need. A type that contains itself with ever larger
/// arguments has no end.
const MAX_SHOWN_TYPES: usize = 100;

/// How the values of a type are written.
enum Layout {
    /// A text without parts.
    Word,
    Array(Ty),
    List(Ty),
    /// A list, a set, an array, a string or a sequence that is computed when it is read
    Sequence(Ty),
    /// A map or a set: its name and the type of its items, which are in a list.
    Keyed(&'static str, Ty),
    Tuple(Case),
    /// The constructor and the names of the fields.
    Record(Case, Vec<String>),
    /// The names and the constructors.
    Union(Vec<(String, Case)>),
}

impl Layout {
    /// The types of the parts of a value.
    fn parts(self) -> Vec<Ty> {
        match self {
            Self::Word => Vec::new(),
            Self::Array(item) | Self::List(item) | Self::Sequence(item) | Self::Keyed(_, item) => {
                vec![item]
            }
            Self::Tuple((.., fields)) | Self::Record((.., fields), _) => fields,
            Self::Union(cases) => cases.into_iter().flat_map(|(_, (.., f))| f).collect(),
        }
    }
}

/// The suffix of an integer in `%A` and the name of its type in .NET.
fn integer_names(con: &str) -> Option<(&'static str, &'static str)> {
    Some(match con {
        "int" => ("", "Int32"),
        "int64" => ("L", "Int64"),
        "int16" => ("s", "Int16"),
        "sbyte" => ("y", "SByte"),
        "byte" => ("uy", "Byte"),
        "uint16" => ("us", "UInt16"),
        "uint32" => ("u", "UInt32"),
        "uint64" => ("UL", "UInt64"),
        "nativeint" => ("n", "IntPtr"),
        "unativeint" => ("un", "UIntPtr"),
        _ => return None,
    })
}

/// The name that .NET gives the type `ty`, or `None` for a type whose name is not known here.
fn dotnet_name(ty: &Ty) -> Option<String> {
    if let Some(item) = argument_of(ty, ARRAY) {
        return dotnet_name(item).map(|name| format!("{name}[]"));
    }
    let Ty::Con(con) = ty else {
        return None;
    };
    let name = match con.as_str() {
        BOOL => "Boolean",
        CHAR => "Char",
        STRING => "String",
        FLOAT => "Double",
        FLOAT32 => "Single",
        BIGINT => "Numerics.BigInteger",
        con => integer_names(con)?.1,
    };
    Some(format!("System.{name}"))
}

/// Whether a value of `ty` may be `null` in .NET.
fn is_nullable(ty: &Ty) -> bool {
    *ty == Ty::con(UNIT) || argument_of(ty, OPTION).is_some()
}

fn unsupported_text(operation: &str, ty: &Ty) -> String {
    format!("unsupported `{operation}` of the type `{ty}`")
}

fn append(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    p2(P::Append, x, y)
}

/// `value`, and then `text`.
fn after(value: FrontendExpr, name: String, text: &str) -> FrontendExpr {
    let_in(name, value, str_lit(text))
}

impl LowerCtx {
    /// The type of `x`, which `operation` needs.
    fn shown_type(operation: &str, x: &TypedExpr) -> Result<Ty, String> {
        match &x.ty {
            Some(ty) => Ok(ty.clone()),
            None if x.is_string => Ok(Ty::con(STRING)),
            None => Err(undetermined(operation)),
        }
    }

    /// `string x` or `%O` of `x`, where `null` is the text of a value that is `null` in .NET.
    pub(super) fn string_of(
        &mut self,
        operation: &str,
        null: &str,
        x: TypedExpr,
    ) -> Result<FrontendExpr, String> {
        if x.is_float {
            self.check_shortest(operation, &x)?;
        }
        let ty = Self::shown_type(operation, &x)?;
        self.check_plain(operation, &ty)?;
        Ok(self.plain(&ty, null, x.expr))
    }

    /// `%A` of `x`, or `%+A`, which reads the types that are private too. `is_default` says that
    /// the format changes neither the width of a line nor the number of parts.
    pub(super) fn structured_text(
        &mut self,
        x: TypedExpr,
        reads_private: bool,
        is_default: bool,
    ) -> Result<FrontendExpr, String> {
        if x.is_float {
            self.check_shortest("%A", &x)?;
        }
        let ty = Self::shown_type("%A", &x)?;
        self.check_layout("%A", reads_private, &ty)?;
        if !is_default && !matches!(self.layout(&ty), Some(Layout::Word)) {
            return Err(format!(
                "unsupported width, precision or `0` of `%A` for the type `{ty}`"
            ));
        }
        Ok(self.lines(&ty, x.expr))
    }

    fn display(&self, ty: &Ty) -> Display {
        let data = ty.head_con().and_then(|c| self.env.inference.data.get(c));
        data.map(|d| d.display).unwrap_or_default()
    }

    fn layout(&self, ty: &Ty) -> Option<Layout> {
        if let Some(case) = self.tuple_case(ty) {
            return Some(Layout::Tuple(case));
        }
        let (head, args) = ty.spine();
        let Ty::Con(con) = head else {
            return None;
        };
        let case = |tag: u32, name: &str, fields: &[&Ty]| {
            let fields = fields.iter().map(|&t| t.clone()).collect();
            (name.to_owned(), (tag, name.to_owned(), fields))
        };
        Some(match (con.as_str(), args.as_slice()) {
            (UNIT | BOOL | CHAR | STRING | FLOAT | BIGINT, []) => Layout::Word,
            (c, []) if is_integer(ty) && integer_names(c).is_some() => Layout::Word,
            (ARRAY, &[item]) => Layout::Array(item.clone()),
            (LIST, &[item]) => Layout::List(item.clone()),
            (SEQ, &[item]) => Layout::Sequence(item.clone()),
            ("Set", &[item]) => Layout::Keyed("set", item.clone()),
            ("Map", &[key, value]) => Layout::Keyed("map", tuple(vec![key.clone(), value.clone()])),
            (OPTION, &[item]) => Layout::Union(vec![
                case(TAG_NONE, "None", &[]),
                case(TAG_SOME, "Some", &[item]),
            ]),
            (VALUE_OPTION, &[item]) => Layout::Union(vec![
                case(TAG_VALUE_NONE, "ValueNone", &[]),
                case(TAG_VALUE_SOME, "ValueSome", &[item]),
            ]),
            (RESULT, &[ok, error]) => Layout::Union(vec![
                case(TAG_OK, "Ok", &[ok]),
                case(TAG_ERROR, "Error", &[error]),
            ]),
            (REF, &[item]) => {
                Layout::Record(self.reference_case(item)?, vec!["contents".to_owned()])
            }
            _ => {
                let data = self.env.inference.data.get(con)?;
                let cases = data.cases_for(&args)?;
                let plain = |name: &str| name.trim_matches('`').to_owned();
                let mut cases = cases.into_iter().map(|c| {
                    let (names, types): (Vec<String>, Vec<Ty>) =
                        c.fields.into_iter().map(|(n, t)| (plain(&n), t)).unzip();
                    (plain(&c.name), names, (c.tag, c.symbol, types))
                });
                if data.display.is_record {
                    let (_, names, case) = cases.next()?;
                    return Some(Layout::Record(case, names));
                }
                let cases: Vec<_> = cases.map(|(name, _, case)| (name, case)).collect();
                // A type without constructors is an enumeration.
                if cases.is_empty() {
                    return self.is_known_enum(con).then_some(Layout::Word);
                }
                Layout::Union(cases)
            }
        })
    }

    /// An error when `%A` of a value of the type `ty` needs a type whose layout is not known.
    fn check_layout(&self, operation: &str, reads_private: bool, ty: &Ty) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let mut open = vec![ty.clone()];
        while let Some(t) = open.pop() {
            if seen.contains(&t) {
                continue;
            }
            let display = self.display(&t);
            let is_known = seen.len() < MAX_SHOWN_TYPES
                && !display.has_own_layout
                && (reads_private || !display.is_private);
            let layout = self.layout(&t).filter(|layout| {
                // .NET raises an exception for a `null` in a set.
                is_known && !matches!(layout, Layout::Keyed("set", item) if is_nullable(item))
            });
            let parts = layout
                .ok_or_else(|| unsupported_text(operation, &t))?
                .parts();
            open.extend(parts);
            seen.insert(t);
        }
        Ok(())
    }

    /// An error when `ToString` of a value of the type `ty` is not known.
    fn check_plain(&self, operation: &str, ty: &Ty) -> Result<(), String> {
        if *ty == Ty::con(STRING_BUILDER) {
            return Ok(());
        }
        let unknown = || unsupported_text(operation, ty);
        match self.layout(ty).ok_or_else(unknown)? {
            Layout::Word => Ok(()),
            Layout::Sequence(_) => Err(unknown()),
            Layout::Array(_) => dotnet_name(ty).map(drop).ok_or_else(unknown),
            // The library has no text for the values of `Result`, and `ToString` of a reference is
            // the name of its type.
            _ if self.display(ty).has_own_text
                || [RESULT, REF].iter().any(|c| ty.head_con() == Some(c)) =>
            {
                Err(unknown())
            }
            Layout::Union(_) if !is_option(ty) => self.check_layout(operation, true, ty),
            Layout::Record(..) => self.check_layout(operation, true, ty),
            layout => layout
                .parts()
                .iter()
                .try_for_each(|part| self.check_plain(operation, part)),
        }
    }

    fn bindings(&mut self, (tag, symbol, fields): &Case) -> Vec<String> {
        self.ctors
            .borrow_mut()
            .register_fixed(symbol.clone(), *tag, fields.len());
        fields.iter().map(|_| self.fresh.fresh("_f")).collect()
    }

    fn shown_alternative(
        &mut self,
        (tag, ctor_name, _): Case,
        bindings: Vec<String>,
        body: FrontendExpr,
    ) -> FrontendAlt {
        let (bindings, body) = self.read_cells(&ctor_name, bindings, body);
        FrontendAlt {
            tag,
            ctor_name,
            bindings,
            body,
        }
    }

    /// `ToString` of `x`, whose type `check_plain` accepts.
    fn plain(&mut self, ty: &Ty, null: &str, x: FrontendExpr) -> FrontendExpr {
        if *ty == Ty::con(STRING_BUILDER) {
            return p1(P::RefGet, x);
        }
        match self.layout(ty) {
            Some(Layout::Word) => self.plain_word(ty, null, x),
            Some(Layout::Array(_)) => {
                let name = dotnet_name(ty).unwrap_or_default();
                after(x, self.fresh.fresh("_array"), &name)
            }
            Some(Layout::List(item)) => self.plain_items("[", ty, &item, x),
            Some(Layout::Keyed(word, item)) => self.plain_items(&format!("{word} ["), ty, &item, x),
            Some(Layout::Tuple(case)) => {
                let bindings = self.bindings(&case);
                let mut text = str_lit("(");
                for (i, (part, name)) in case.2.iter().zip(&bindings).enumerate() {
                    if i > 0 {
                        text = append(text, str_lit(", "));
                    }
                    // `Tuple.ToString` writes nothing for `null`.
                    text = append(text, self.plain(part, "", var(name)));
                }
                let body = append(text, str_lit(")"));
                case_expr(x, vec![self.shown_alternative(case, bindings, body)], None)
            }
            Some(Layout::Union(cases)) if is_option(ty) => {
                let is_value = ty.head_con() == Some(VALUE_OPTION);
                let alts = cases
                    .into_iter()
                    .map(|(name, case)| {
                        let bindings = self.bindings(&case);
                        let body = match (case.2.first(), bindings.first()) {
                            (Some(item), Some(binding)) => {
                                let text = self.plain(item, "null", var(binding));
                                if is_value {
                                    text
                                } else {
                                    append(append(str_lit("Some("), text), str_lit(")"))
                                }
                            }
                            _ => str_lit(if is_value { name.as_str() } else { null }),
                        };
                        self.shown_alternative(case, bindings, body)
                    })
                    .collect();
                case_expr(x, alts, None)
            }
            // `ToString` of a record and of a union is `%+A`.
            _ => self.lines(ty, x),
        }
    }

    fn plain_word(&mut self, ty: &Ty, null: &str, x: FrontendExpr) -> FrontendExpr {
        if let Some(con) = ty.head_con()
            && let Some(cases) = self.enum_cases(con)
        {
            return self.enum_name(con, &cases, x);
        }
        match ty.head_con() {
            Some(UNIT) => after(x, self.fresh.fresh("_unit"), null),
            Some(BOOL) => if_else(x, str_lit("True"), str_lit("False")),
            Some(CHAR) => p1(P::CharToStr, x),
            Some(STRING) => x,
            Some(FLOAT) => self.string_of_float(x),
            _ => self.integer(ty, x),
        }
    }

    fn is_known_enum(&self, con: &str) -> bool {
        self.env
            .inference
            .runtime_types
            .get(con)
            .is_some_and(|r| matches!(r.kind, RuntimeKind::Enum { is_int: true }))
            && self.enum_cases(con).is_some()
    }

    fn enum_cases(&self, con: &str) -> Option<Vec<(String, i64)>> {
        if !self
            .env
            .inference
            .runtime_types
            .get(con)
            .is_some_and(|r| matches!(r.kind, RuntimeKind::Enum { is_int: true }))
        {
            return None;
        }
        let strip_backticks = |s: &str| {
            s.strip_prefix("``")
                .and_then(|inner| inner.strip_suffix("``"))
                .unwrap_or(s)
                .to_owned()
        };
        let collect_from = |tname: &str, map: &std::collections::BTreeMap<String, LiteralValue>| {
            let prefix = format!("{tname}.");
            let mut out: Vec<(String, i64)> = map
                .iter()
                .filter_map(|(k, v)| {
                    let cname = k.strip_prefix(&prefix)?;
                    if cname.contains('.') {
                        return None;
                    }
                    let LiteralValue::Int(val) = v else {
                        return None;
                    };
                    Some((strip_backticks(cname), *val))
                })
                .collect();
            out.sort_by_key(|(name, val)| (*val, name.clone()));
            out
        };
        let local_tname = if self.module_path.0.is_empty() {
            Some(con)
        } else {
            con.strip_prefix(&format!("{}.", self.module_path.dotted()))
        };
        if let Some(tname) = local_tname {
            let cases = collect_from(tname, &self.literals);
            if !cases.is_empty() {
                return Some(cases);
            }
        }
        for (m, entry) in &self.env.modules {
            let tname = if m.0.is_empty() {
                Some(con)
            } else {
                con.strip_prefix(&format!("{}.", m.dotted()))
            };
            if let Some(tname) = tname {
                let cases = collect_from(tname, &entry.literals);
                if !cases.is_empty() {
                    return Some(cases);
                }
            }
        }
        None
    }

    fn enum_name(&mut self, con: &str, cases: &[(String, i64)], x: FrontendExpr) -> FrontendExpr {
        let cases_owned: Vec<(String, i64)> = cases.to_vec();
        let name = self.runtime(&format!("enum_str_{con}"), |ctx, name| {
            let fallback = p1(P::IntToStr, var("e"));
            let body = cases_owned
                .into_iter()
                .rev()
                .fold(fallback, |rest, (cname, val)| {
                    if_else(p2(P::Eq, var("e"), int(val)), str_lit(&cname), rest)
                });
            ctx.define(name, &["e"], body);
        });
        app(name, vec![x])
    }

    /// The first items of the list `xs` after `first`. `ty` is the type of the collection.
    fn plain_items(&mut self, first: &str, ty: &Ty, item: &Ty, xs: FrontendExpr) -> FrontendExpr {
        let f = self.type_function(Relation::Plain, ty, |ctx, name| {
            let [xs, text, left] = ["_xs", "_text", "_left"].map(|n| ctx.fresh.fresh(n));
            let nil = ctx.shown_alternative(
                (TAG_NIL, "Nil".to_owned(), Vec::new()),
                Vec::new(),
                append(var(&text), str_lit("]")),
            );
            let cons = (TAG_CONS, "_Cons".to_owned(), vec![item.clone(), ty.clone()]);
            let bindings = ctx.bindings(&cons);
            let is = |n| p2(P::Eq, var(&left), int(n));
            let separator = if_else(is(SHOWN_ITEMS), str_lit(""), str_lit("; "));
            let shown = ctx.plain(item, "null", var(&bindings[0]));
            let longer = append(append(var(&text), separator), shown);
            let fewer = p2(P::Sub, var(&left), int(1));
            let next = app(name, vec![var(&bindings[1]), longer, fewer]);
            let cut = append(var(&text), str_lit("; ... ]"));
            let body = if_else(is(0), cut, next);
            let alts = vec![nil, ctx.shown_alternative(cons, bindings, body)];
            let body = case_expr(var(&xs), alts, None);
            simple_fn(name, false, vec![xs, text, left], body)
        });
        app(f, vec![xs, str_lit(first), int(SHOWN_ITEMS)])
    }

    pub(super) fn integer(&mut self, ty: &Ty, x: FrontendExpr) -> FrontendExpr {
        if is_exact(ty) {
            return exact::show(&mut self.fresh, x);
        }
        if !is_unsigned_64(ty) {
            return p1(P::IntToStr, x);
        }
        let name = self.runtime("unsigned", |ctx, name| {
            // The machine writes integers with a sign.
            let digits = |op| p1(P::IntToStr, p2(op, var("n"), int(10)));
            let all = append(digits(P::UDiv), digits(P::UMod));
            let is_large = p2(P::Lt, var("n"), int(0));
            let body = if_else(is_large, all, p1(P::IntToStr, var("n")));
            ctx.define(name, &["n"], body);
        });
        app(name, vec![x])
    }

    /// `%A` of a value of the type `ty`, whose layout is [`Layout::Word`].
    fn word(&mut self, ty: &Ty, x: FrontendExpr) -> FrontendExpr {
        if let Some(con) = ty.head_con()
            && let Some(cases) = self.enum_cases(con)
        {
            return self.enum_name(con, &cases, x);
        }
        match ty.head_con() {
            Some(UNIT) => after(x, self.fresh.fresh("_unit"), "()"),
            Some(BOOL) => if_else(x, str_lit("true"), str_lit("false")),
            Some(CHAR) => self.quoted_char(x),
            Some(STRING) => append(append(str_lit("\""), x), str_lit("\"")),
            Some(FLOAT) => self.structured_float(x),
            con => {
                let suffix = con.and_then(integer_names).map_or("", |(suffix, _)| suffix);
                let text = self.integer(ty, x);
                if suffix.is_empty() {
                    text
                } else {
                    append(text, str_lit(suffix))
                }
            }
        }
    }

    /// `%A` of a character.
    fn quoted_char(&mut self, c: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("quoted_char", |ctx, name| {
            let c = || var("c");
            let is = |code| p2(P::Eq, c(), int(code));
            let digit = |unit| p1(P::IntToStr, p2(P::Mod, p2(P::Div, c(), int(unit)), int(10)));
            let code = append(
                append(str_lit("\\"), digit(100)),
                append(digit(10), digit(1)),
            );
            let is_control = if_else(
                p2(P::Lt, c(), int(32)),
                bool_lit(true),
                if_else(
                    p2(P::Lt, c(), int(127)),
                    bool_lit(false),
                    p2(P::Lt, c(), int(160)),
                ),
            );
            let plain = if_else(is_control, code, p1(P::CharToStr, c()));
            let escapes = [('\'', "\\'"), ('\\', "\\\\"), ('\u{8}', "\\b")];
            let text = escapes.into_iter().fold(plain, |rest, (escaped, text)| {
                if_else(is(i64::from(u32::from(escaped))), str_lit(text), rest)
            });
            let quoted = append(append(str_lit("'"), text), str_lit("'"));
            ctx.define(name, &["c"], quoted);
        });
        app(name, vec![c])
    }

    // The lines of `%A` ---------------------------------------------------------------
    //
    // The functions below take the text so far and the column of its end, which are a pair, and
    // give the pair after a value. FSharp.Core counts a line break inside a string as a character
    // of the line, so the column cannot be read from the text.

    /// `%A` of `x`, whose type `check_layout` accepts.
    fn lines(&mut self, ty: &Ty, x: FrontendExpr) -> FrontendExpr {
        // A line without a place for a break has any width.
        if matches!(self.layout(ty), Some(Layout::Word)) {
            return self.word(ty, x);
        }
        let start = make_con(TAG_TUPLE2, "_Tuple2", vec![str_lit(""), int(0)]);
        let value = self.fresh.fresh("_value");
        let lines = self.value(ty, false, var(&value), start);
        let name = self.runtime("lines", |ctx, name| {
            let message = "unsupported `%A` of a value with too many parts";
            let stop = unsupported(&mut ctx.fresh, message);
            let body = ctx.with_lines(var("lines"), |_, text, _| {
                let fits = p2(P::Le, p1(P::StrLen, var(text)), int(MAX_LENGTH));
                if_else(fits, var(text), stop)
            });
            ctx.define(name, &["lines"], body);
        });
        let_in(value, x, app(name, vec![lines]))
    }

    /// `body` with the names of the text and the column of `lines`.
    fn with_lines(
        &mut self,
        lines: FrontendExpr,
        body: impl FnOnce(&mut Self, &str, &str) -> FrontendExpr,
    ) -> FrontendExpr {
        let pair = (
            TAG_TUPLE2,
            "_Tuple2".to_owned(),
            vec![Ty::con(STRING), Ty::con(INT)],
        );
        let bindings = self.bindings(&pair);
        let body = body(self, &bindings[0], &bindings[1]);
        case_expr(
            lines,
            vec![self.shown_alternative(pair, bindings, body)],
            None,
        )
    }

    /// `lines` with `s` after them.
    fn write(&mut self, lines: FrontendExpr, s: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("write", |ctx, name| {
            let message =
                "unsupported `%A` of a value that needs a line of more than 80 characters";
            let stop = unsupported(&mut ctx.fresh, message);
            let body = ctx.with_lines(var("lines"), |_, text, column| {
                let end = p2(P::Add, var(column), p1(P::StrLen, var("s")));
                let longer = vec![append(var(text), var("s")), var("end")];
                let fits = p2(P::Le, var("end"), int(LINE_WIDTH));
                let longer = make_con(TAG_TUPLE2, "_Tuple2", longer);
                let_in("end", end, if_else(fits, longer, stop))
            });
            ctx.define(name, &["lines", "s"], body);
        });
        app(name, vec![lines, s])
    }

    /// `lines` with a new line that starts at `column`.
    fn new_line(&mut self, lines: FrontendExpr, column: FrontendExpr) -> FrontendExpr {
        let name = self.runtime("new_line", |ctx, name| {
            let body = ctx.with_lines(var("lines"), |ctx, text, _| {
                let line = append(var(text), str_lit("\n"));
                let text = ctx.repeated(line, var("column"), str_lit(" "));
                make_con(TAG_TUPLE2, "_Tuple2", vec![text, var("column")])
            });
            ctx.define(name, &["lines", "column"], body);
        });
        app(name, vec![lines, column])
    }

    /// `lines` with the value `x` after them. `is_argument` says that `x` is the only field of a
    /// constructor.
    fn value(
        &mut self,
        ty: &Ty,
        is_argument: bool,
        x: FrontendExpr,
        lines: FrontendExpr,
    ) -> FrontendExpr {
        match self.layout(ty) {
            None => unsupported(&mut self.fresh, &unsupported_text("%A", ty)),
            Some(Layout::Word) => {
                let word = self.word(ty, x);
                self.write(lines, word)
            }
            Some(Layout::Keyed(word, _)) => {
                let (open, close) = if is_argument { ("(", ")") } else { ("", "") };
                let lines = self.write(lines, str_lit(format!("{open}{word} ")));
                let f = self.value_function(ty);
                let lines = app(f, vec![x, int(0), lines]);
                if close.is_empty() {
                    lines
                } else {
                    self.write(lines, str_lit(close))
                }
            }
            Some(layout) => {
                let is_argument =
                    is_argument && matches!(layout, Layout::Union(_) | Layout::Sequence(_));
                let f = self.value_function(ty);
                app(f, vec![x, int(i64::from(is_argument)), lines])
            }
        }
    }

    /// The function of a value of the type `ty`, a number and the lines before the value. The
    /// number is 1 for the only field of a constructor, or the number of the items of a collection
    /// that the lines have.
    fn value_function(&mut self, ty: &Ty) -> String {
        self.type_function(Relation::Structured, ty, |ctx, name| {
            let [x, n, lines] = ["_x", "_n", "_lines"].map(|v| ctx.fresh.fresh(v));
            let body = ctx.value_body(name, ty, [&x, &n, &lines]);
            simple_fn(name, false, vec![x, n, lines], body)
        })
    }

    fn value_body(&mut self, name: &str, ty: &Ty, [x, n, lines]: [&str; 3]) -> FrontendExpr {
        let is = |count| p2(P::Eq, var(n), int(count));
        let next = p2(P::Add, var(n), int(1));
        match self.layout(ty) {
            None | Some(Layout::Word) => unsupported(&mut self.fresh, &unsupported_text("%A", ty)),
            Some(Layout::Array(item)) => {
                let end = if_else(is(0), str_lit("[||]"), str_lit("|]"));
                let end = self.write(var(lines), end);
                let open = if_else(is(0), str_lit("[|"), str_lit("; "));
                let shown = self.write(var(lines), open);
                let first = self.fresh.fresh("_item");
                let shown = self.value(&item, false, var(&first), shown);
                let rest = let_in(
                    first,
                    p2(P::ArrayGet, var(x), var(n)),
                    app(name, vec![var(x), next, shown]),
                );
                if_else(p2(P::Eq, var(n), p1(P::ArrayLen, var(x))), end, rest)
            }
            Some(Layout::Sequence(item)) => self.sequence_body(&item, [x, n, lines]),
            Some(Layout::List(item)) => self.list_body(name, ty, &item, [x, n, lines], false),
            Some(Layout::Keyed(_, item)) => self.list_body(name, ty, &item, [x, n, lines], true),
            Some(Layout::Tuple(case)) => {
                let bindings = self.bindings(&case);
                let body = self.items(&case.2, &bindings, var(lines));
                case_expr(
                    var(x),
                    vec![self.shown_alternative(case, bindings, body)],
                    None,
                )
            }
            Some(Layout::Record(case, names)) => {
                let bindings = self.bindings(&case);
                let [start, column] = ["_start", "_column"].map(|v| self.fresh.fresh(v));
                let mut body = var(&start);
                for (i, field) in names.iter().enumerate() {
                    if i > 0 {
                        body = self.new_line(body, var(&column));
                    }
                    body = self.write(body, str_lit(format!("{field} = ")));
                    body = self.value(&case.2[i], false, var(&bindings[i]), body);
                }
                let body = self.write(body, str_lit(" }"));
                let of_start = self.with_lines(var(&start), |_, _, column| var(column));
                let body = let_in(column, of_start, body);
                let body = let_in(start, self.write(var(lines), str_lit("{ ")), body);
                case_expr(
                    var(x),
                    vec![self.shown_alternative(case, bindings, body)],
                    None,
                )
            }
            Some(Layout::Union(cases)) => {
                let alts = cases
                    .into_iter()
                    .map(|(name, case)| {
                        let bindings = self.bindings(&case);
                        let body = self.case_body(&name, &case.2, &bindings, [n, lines]);
                        self.shown_alternative(case, bindings, body)
                    })
                    .collect();
                case_expr(var(x), alts, None)
            }
        }
    }

    /// The value `x` of the type `seq<item>`, which is written as the value that it is. A sequence
    /// is read while its items are written, one item further than those.
    fn sequence_body(&mut self, item: &Ty, [x, is_argument, lines]: [&str; 3]) -> FrontendExpr {
        let of = |con: &str| Ty::app(Ty::con(con), item.clone());
        // The text around the only field of a constructor
        let closing = |text| if_else(p2(P::Eq, var(is_argument), int(1)), text, str_lit(""));
        let mut unknown = |why: &str| {
            let why = format!("cannot write a value of the type `seq` that {why}");
            unsupported(&mut self.fresh, &why)
        };
        let (other, unknown) = (
            unknown("is no collection"),
            unknown("may be a set or a map"),
        );

        let [n, x_item, before] = ["_n", "_item", "_before"].map(|v| self.fresh.fresh(v));
        let is_first = p2(P::Eq, var(&n), int(0));
        let open = if_else(is_first.clone(), str_lit("["), str_lit("; "));
        let written = self.write(var(&before), open);
        let written = self.value(item, false, var(&x_item), written);
        let params = vec![n.clone(), x_item, before.clone()];
        let write = self.lift_closure(params, written, &BTreeSet::new());
        let is_cut = p2(P::Eq, var(&n), int(-1));
        let end = if_else(is_first, str_lit("[]"), str_lit("]"));
        let end = append(
            if_else(is_cut, str_lit("; ...]"), end),
            closing(str_lit(")")),
        );
        let closed = self.write(var(&before), end);
        let captured = BTreeSet::from([is_argument.to_owned()]);
        let close = self.lift_closure(vec![n, before], closed, &captured);
        // FSharp.Core writes an exception in the place of the sequence.
        let e = self.fresh.fresh("_e");
        let error = append(str_lit("Error: "), message(var(&e)));
        let error = self.write(var(lines), error);
        let fail = self.lift_closure(vec![e], error, &BTreeSet::from([lines.to_owned()]));

        let named = self.write(var(lines), append(closing(str_lit("(")), str_lit("seq ")));
        let args = vec![int(SHOWN_SEQUENCE), write, close, fail, named, var(x)];
        let sequence = sequence_function("__show", args);

        let set = if is_nullable(item) {
            // .NET raises an exception for a `null` in a set.
            unknown.clone()
        } else {
            let mut set = |is_argument| {
                let items = sequence_function("toList", vec![var(x)]);
                self.value(&of("Set"), is_argument, items, var(lines))
            };
            if_else(p2(P::Eq, var(is_argument), int(1)), set(true), set(false))
        };
        let string = if *item == Ty::con(CHAR) {
            self.value(&Ty::con(STRING), false, var(x), var(lines))
        } else {
            other.clone()
        };
        let list = self.value(&of(LIST), false, var(x), var(lines));
        let array = self.value(&of(ARRAY), false, var(x), var(lines));

        let kind = self.fresh.fresh("_kind");
        let body = [
            (KIND_LIST, list),
            (KIND_ARRAY, array),
            (KIND_STRING, string),
            (KIND_SEQUENCE, sequence.clone()),
            (KIND_EMPTY, sequence),
            (KIND_SET, set),
            (KIND_UNKNOWN, unknown),
        ]
        .into_iter()
        .fold(other, |rest, (k, shown)| {
            if_else(p2(P::Eq, var(&kind), int(k)), shown, rest)
        });
        let_in(kind, self.sequence_kind(var(x)), body)
    }

    /// The function of the items of a list, or of a map or a set when `is_keyed` holds. The caller
    /// writes the name of a map or a set.
    fn list_body(
        &mut self,
        name: &str,
        ty: &Ty,
        item: &Ty,
        [x, n, lines]: [&str; 3],
        is_keyed: bool,
    ) -> FrontendExpr {
        let is = |count| p2(P::Eq, var(n), int(count));
        let end = if_else(is(0), str_lit("[]"), str_lit("]"));
        let end = self.write(var(lines), end);
        let nil = self.shown_alternative((TAG_NIL, "Nil".to_owned(), Vec::new()), Vec::new(), end);
        let cons = (TAG_CONS, "_Cons".to_owned(), vec![item.clone(), ty.clone()]);
        let bindings = self.bindings(&cons);
        let first = var(&bindings[0]);
        let open = if_else(is(0), str_lit("["), str_lit("; "));
        let shown = self.write(var(lines), open);
        let shown = if ty.head_con() == Some("Map") {
            self.pair(item, first, shown)
        } else {
            self.value(item, false, first, shown)
        };
        let next = p2(P::Add, var(n), int(1));
        let next = app(name, vec![var(&bindings[1]), next, shown]);
        let body = if is_keyed {
            let cut = self.write(var(lines), str_lit("; ...]"));
            if_else(is(SHOWN_KEYED), cut, next)
        } else {
            next
        };
        case_expr(
            var(x),
            vec![nil, self.shown_alternative(cons, bindings, body)],
            None,
        )
    }

    /// `(a, b)` for the values `xs` of the types `types`.
    fn items(&mut self, types: &[Ty], xs: &[String], lines: FrontendExpr) -> FrontendExpr {
        let mut result = lines;
        for (i, (ty, x)) in types.iter().zip(xs).enumerate() {
            result = self.write(result, str_lit(if i == 0 { "(" } else { ", " }));
            result = self.value(ty, false, var(x), result);
        }
        self.write(result, str_lit(")"))
    }

    /// An item of a map. FSharp.Core forgets the types of the key and of the value, so it writes
    /// `null` for `None` and `()`.
    fn pair(&mut self, ty: &Ty, x: FrontendExpr, lines: FrontendExpr) -> FrontendExpr {
        let Some(Layout::Tuple(case)) = self.layout(ty) else {
            return self.value(ty, false, x, lines);
        };
        let bindings = self.bindings(&case);
        let mut body = lines;
        for (i, (ty, name)) in case.2.iter().zip(&bindings).enumerate() {
            body = self.write(body, str_lit(if i == 0 { "(" } else { ", " }));
            let before = self.fresh.fresh("_before");
            let null = self.write(var(&before), str_lit("null"));
            let shown = if *ty == Ty::con(UNIT) {
                null
            } else {
                let shown = self.value(ty, false, var(name), var(&before));
                if is_nullable(ty) {
                    let none = (TAG_NONE, "None".to_owned(), Vec::new());
                    self.bindings(&none);
                    let none = self.shown_alternative(none, Vec::new(), null);
                    case_expr(var(name), vec![none], Some(shown))
                } else {
                    shown
                }
            };
            body = let_in(before, body, shown);
        }
        let body = self.write(body, str_lit(")"));
        case_expr(x, vec![self.shown_alternative(case, bindings, body)], None)
    }

    /// The case `name` of a union with the fields `xs`.
    fn case_body(
        &mut self,
        name: &str,
        types: &[Ty],
        xs: &[String],
        [is_argument, lines]: [&str; 2],
    ) -> FrontendExpr {
        if types.is_empty() {
            return self.write(var(lines), str_lit(name));
        }
        let is_argument = || p2(P::Eq, var(is_argument), int(1));
        let open = if_else(
            is_argument(),
            str_lit(format!("({name} ")),
            str_lit(format!("{name} ")),
        );
        let opened = self.write(var(lines), open);
        let shown = match (types, xs) {
            ([ty], [x]) => self.value(ty, true, var(x), opened),
            _ => self.items(types, xs, opened),
        };
        let whole = self.fresh.fresh("_whole");
        let closed = self.write(var(&whole), str_lit(")"));
        let body = if_else(is_argument(), closed, var(&whole));
        let_in(whole, shown, body)
    }

    /// A runtime helper that turns `null` (`0`) into `""` and leaves any string unchanged.
    fn null_to_empty(&mut self) -> String {
        self.runtime("null_to_empty", |ctx, name| {
            let is_zero = p2(P::Eq, var("s"), int(0));
            let body = if_else(
                p1(P::ExactIsSmall, var("s")),
                if_else(is_zero, str_lit(""), var("s")),
                var("s"),
            );
            ctx.define(name, &["s"], body);
        })
    }

    pub(super) fn is_null_str(x: &str) -> FrontendExpr {
        if_else(
            p1(P::ExactIsSmall, var(x)),
            p2(P::Eq, var(x), int(0)),
            bool_lit(false),
        )
    }

    fn lower_ascii_byte(b: &str) -> FrontendExpr {
        let is_upper = if_else(
            p2(P::Ge, var(b), int(65)),
            p2(P::Le, var(b), int(90)),
            bool_lit(false),
        );
        if_else(is_upper, p2(P::Add, var(b), int(32)), var(b))
    }

    pub(super) fn string_equals_ordinal(&mut self) -> String {
        self.runtime("string_equals_ordinal", |ctx, name| {
            let body = if_else(
                Self::is_null_str("a"),
                Self::is_null_str("b"),
                if_else(
                    Self::is_null_str("b"),
                    bool_lit(false),
                    p2(P::StrEq, var("a"), var("b")),
                ),
            );
            ctx.define(name, &["a", "b"], body);
        })
    }

    pub(super) fn string_equals_ignore_case(&mut self) -> String {
        self.runtime("string_equals_ignore_case", |ctx, name| {
            let loop_name = format!("{name}__loop");
            let cmp_bytes = let_in(
                "ca",
                p2(P::StrByteAt, var("a"), var("i")),
                let_in(
                    "cb",
                    p2(P::StrByteAt, var("b"), var("i")),
                    if_else(
                        p2(
                            P::Eq,
                            Self::lower_ascii_byte("ca"),
                            Self::lower_ascii_byte("cb"),
                        ),
                        app(
                            &loop_name,
                            vec![var("a"), var("b"), p2(P::Add, var("i"), int(1)), var("n")],
                        ),
                        bool_lit(false),
                    ),
                ),
            );
            let loop_body = if_else(p2(P::Ge, var("i"), var("n")), bool_lit(true), cmp_bytes);
            ctx.define(&loop_name, &["a", "b", "i", "n"], loop_body);
            let non_null = let_in(
                "n",
                p1(P::StrLen, var("a")),
                if_else(
                    p2(P::Eq, var("n"), p1(P::StrLen, var("b"))),
                    app(&loop_name, vec![var("a"), var("b"), int(0), var("n")]),
                    bool_lit(false),
                ),
            );
            let body = if_else(
                Self::is_null_str("a"),
                Self::is_null_str("b"),
                if_else(Self::is_null_str("b"), bool_lit(false), non_null),
            );
            ctx.define(name, &["a", "b"], body);
        })
    }

    fn string_equals_cmp(&mut self) -> String {
        let ord = self.string_equals_ordinal();
        let ci = self.string_equals_ignore_case();
        self.runtime("string_equals_cmp", |ctx, name| {
            let valid = if_else(
                p2(P::Ge, var("cmp"), int(0)),
                p2(P::Le, var("cmp"), int(5)),
                bool_lit(false),
            );
            let ignore_case = if_else(
                p2(P::Eq, var("cmp"), int(1)),
                bool_lit(true),
                if_else(
                    p2(P::Eq, var("cmp"), int(3)),
                    bool_lit(true),
                    p2(P::Eq, var("cmp"), int(5)),
                ),
            );
            let invalid = exceptions::raise(
                exceptions::ARGUMENT,
                str_lit("The value is not a valid StringComparison value."),
            );
            let body = if_else(
                valid,
                if_else(
                    ignore_case,
                    app(&ci, vec![var("a"), var("b")]),
                    app(&ord, vec![var("a"), var("b")]),
                ),
                invalid,
            );
            ctx.define(name, &["a", "b", "cmp"], body);
        })
    }

    /// `String.Equals(a, b)` or `String.Equals(a, b, comparison)`.
    pub(super) fn string_equals(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(node, "unsupported call of `String.Equals`"));
        };
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let expr = match (&arg.expr, parts.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 2 => {
                let ord = self.string_equals_ordinal();
                app(ord, fields.clone())
            }
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE3,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 3 => {
                let cmp = self.string_equals_cmp();
                app(cmp, fields.clone())
            }
            (_, 2) => {
                let ord = self.string_equals_ordinal();
                let [a, b] = ["_eqa", "_eqb"].map(|n| self.fresh.fresh(n));
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![a.clone(), b.clone()],
                        body: app(ord, vec![var(a), var(b)]),
                    }],
                    None,
                )
            }
            (_, 3) => {
                let cmp = self.string_equals_cmp();
                let [a, b, c] = ["_eqa", "_eqb", "_eqc"].map(|n| self.fresh.fresh(n));
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE3,
                        ctor_name: "_Tuple3".to_owned(),
                        bindings: vec![a.clone(), b.clone(), c.clone()],
                        body: app(cmp, vec![var(a), var(b), var(c)]),
                    }],
                    None,
                )
            }
            _ => return Err(error_at(node, "unsupported call of `String.Equals`")),
        };
        Ok(TypedExpr::scalar(expr).of_type(&Ty::con(BOOL)))
    }

    /// `s.Equals(other)` or `s.Equals(other, comparison)`.
    pub(super) fn string_equals_instance(
        &mut self,
        node: &CstNode,
        recv: TypedExpr,
        arg: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let rv = self.fresh.fresh("_eqthis");
        let null_err = exceptions::raise(
            exceptions::NULL_REFERENCE,
            str_lit("Object reference not set to an instance of an object."),
        );
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let body = match (&arg.expr, parts.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 2 => {
                let cmp = self.string_equals_cmp();
                app(cmp, vec![var(&rv), fields[0].clone(), fields[1].clone()])
            }
            (_, 2) => {
                let cmp = self.string_equals_cmp();
                let [b, c] = ["_eqb", "_eqc"].map(|n| self.fresh.fresh(n));
                case_expr(
                    arg.expr,
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![b.clone(), c.clone()],
                        body: app(cmp, vec![var(&rv), var(b), var(c)]),
                    }],
                    None,
                )
            }
            (_, 0) => {
                let ord = self.string_equals_ordinal();
                app(ord, vec![var(&rv), arg.expr])
            }
            _ => return Err(error_at(node, "unsupported call of `String.Equals`")),
        };
        let checked = if_else(Self::is_null_str(&rv), null_err, body);
        Ok(TypedExpr::scalar(let_in(rv, recv.expr, checked)).of_type(&Ty::con(BOOL)))
    }

    /// `s.ToLowerInvariant()` (`upper = false`) or `s.ToUpperInvariant()` (`upper = true`).
    pub(super) fn string_change_case(&mut self, upper: bool) -> String {
        let (name, lo, hi, delta) = if upper {
            ("string_to_upper", 97, 122, -32)
        } else {
            ("string_to_lower", 65, 90, 32)
        };
        self.runtime(name, |ctx, name| {
            let loop_name = format!("{name}__loop");
            let is_letter = if_else(
                p2(P::Ge, var("b"), int(lo)),
                p2(P::Le, var("b"), int(hi)),
                bool_lit(false),
            );
            let mapped = if_else(is_letter, p2(P::Add, var("b"), int(delta)), var("b"));
            let next = app(
                &loop_name,
                vec![
                    var("s"),
                    p2(P::Add, var("i"), int(1)),
                    var("n"),
                    append(var("acc"), p1(P::CharToStr, var("b2"))),
                ],
            );
            let step = let_in(
                "b",
                p2(P::StrByteAt, var("s"), var("i")),
                let_in("b2", mapped, next),
            );
            let loop_body = if_else(p2(P::Ge, var("i"), var("n")), var("acc"), step);
            ctx.define(&loop_name, &["s", "i", "n", "acc"], loop_body);
            let null_err = exceptions::raise(
                exceptions::NULL_REFERENCE,
                str_lit("Object reference not set to an instance of an object."),
            );
            let body = if_else(
                Self::is_null_str("s"),
                null_err,
                app(
                    &loop_name,
                    vec![var("s"), int(0), p1(P::StrLen, var("s")), str_lit("")],
                ),
            );
            ctx.define(name, &["s"], body);
        })
    }

    /// `String.Join(sep, values)` or `String.Join(sep, arr, startIndex, count)`.
    pub(super) fn string_join(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(node, "unsupported call of `String.Join`"));
        };
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let expr = match (&arg.expr, parts.as_slice()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 2 => self.join_values(
                fields[0].clone(),
                parts.first().copied(),
                fields[1].clone(),
                parts.get(1).copied(),
            )?,
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE4,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 4 => {
                let slice = app(
                    qualified_symbol(&ModulePath::from_dotted("Array"), "sub"),
                    fields[1..4].to_vec(),
                );
                self.join_values(
                    fields[0].clone(),
                    parts.first().copied(),
                    slice,
                    parts.get(1).copied(),
                )?
            }
            (_, [sep_ty, values_ty]) => {
                let [sep, values] = ["_jsep", "_jvals"].map(|n| self.fresh.fresh(n));
                let body =
                    self.join_values(var(&sep), Some(*sep_ty), var(&values), Some(*values_ty))?;
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![sep, values],
                        body,
                    }],
                    None,
                )
            }
            (_, [sep_ty, arr_ty, _, _]) => {
                let [sep, arr, start, count] =
                    ["_jsep", "_jarr", "_jstart", "_jcount"].map(|n| self.fresh.fresh(n));
                let slice = app(
                    qualified_symbol(&ModulePath::from_dotted("Array"), "sub"),
                    vec![var(&arr), var(&start), var(&count)],
                );
                let body = self.join_values(var(&sep), Some(*sep_ty), slice, Some(*arr_ty))?;
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE4,
                        ctor_name: "_Tuple4".to_owned(),
                        bindings: vec![sep, arr, start, count],
                        body,
                    }],
                    None,
                )
            }
            _ => return Err(error_at(node, "unsupported call of `String.Join`")),
        };
        Ok(TypedExpr::string(expr).of_type(&Ty::con(STRING)))
    }

    fn join_values(
        &mut self,
        sep: FrontendExpr,
        sep_ty: Option<&Ty>,
        values: FrontendExpr,
        values_ty: Option<&Ty>,
    ) -> Result<FrontendExpr, String> {
        let safe_sep = if sep_ty.is_some_and(|t| *t == Ty::con(CHAR)) {
            p1(P::CharToStr, sep)
        } else if matches!(sep, FrontendExpr::StrLit(_)) {
            sep
        } else {
            let helper = self.null_to_empty();
            app(helper, vec![sep])
        };
        let list = app(
            qualified_symbol(&ModulePath::from_dotted("__Sequence"), "toList"),
            vec![values],
        );
        let item_ty = values_ty.and_then(|ty| {
            if *ty == Ty::con(STRING) {
                Some(Ty::con(CHAR))
            } else {
                [LIST, ARRAY, SEQ, "Set"]
                    .iter()
                    .find_map(|c| argument_of(ty, c).cloned())
            }
        });
        let x = self.fresh.fresh("_jitem");
        let shown = match item_ty.filter(|t| *t != Ty::con(STRING) && is_determined(t)) {
            Some(t) if t == Ty::con(OBJ) => {
                let helper = self.object_to_str();
                app(helper, vec![var(&x)])
            }
            Some(t) => self.string_of("String.Join", "", TypedExpr::scalar(var(&x)).of_type(&t))?,
            None => {
                let helper = self.null_to_empty();
                app(helper, vec![var(&x)])
            }
        };
        let mapper = self.lift_closure(vec![x], shown, &BTreeSet::new());
        let strings = app(
            qualified_symbol(&ModulePath::from_dotted("__CoreList"), "map"),
            vec![mapper, list],
        );
        Ok(app(
            qualified_symbol(&ModulePath::from_dotted("String"), "concat"),
            vec![safe_sep, strings],
        ))
    }

    fn object_to_str(&mut self) -> String {
        let null_to_empty = self.null_to_empty();
        let float_name = self.runtime("object_float_to_str", |ctx, name| {
            let text = ctx.string_of_float(var("f"));
            ctx.define(name, &["f"], text);
        });
        let uint_name = self.runtime("unsigned", |ctx, name| {
            let digits = |op| p1(P::IntToStr, p2(op, var("n"), int(10)));
            let all = append(digits(P::UDiv), digits(P::UMod));
            let is_large = p2(P::Lt, var("n"), int(0));
            let body = if_else(is_large, all, p1(P::IntToStr, var("n")));
            ctx.define(name, &["n"], body);
        });
        self.runtime("object_to_str", |ctx, name| {
            let is_ty = |s: &str| p2(P::StrEq, var("_ty"), str_lit(s));
            let named = if_else(
                is_ty("System.String"),
                app(&null_to_empty, vec![var("_val")]),
                if_else(
                    is_ty("System.Boolean"),
                    if_else(var("_val"), str_lit("True"), str_lit("False")),
                    if_else(
                        is_ty("System.Char"),
                        p1(P::CharToStr, var("_val")),
                        if_else(
                            is_ty("System.Double"),
                            app(&float_name, vec![var("_val")]),
                            if_else(
                                is_ty("System.Single"),
                                app(&float_name, vec![var("_val")]),
                                if_else(
                                    is_ty("System.UInt32"),
                                    app(&uint_name, vec![var("_val")]),
                                    if_else(
                                        is_ty("System.UInt64"),
                                        app(&uint_name, vec![var("_val")]),
                                        if_else(
                                            is_ty("System.Int32"),
                                            p1(P::IntToStr, var("_val")),
                                            if_else(
                                                is_ty("System.Int64"),
                                                p1(P::IntToStr, var("_val")),
                                                if_else(
                                                    is_ty("System.Int16"),
                                                    p1(P::IntToStr, var("_val")),
                                                    if_else(
                                                        is_ty("System.SByte"),
                                                        p1(P::IntToStr, var("_val")),
                                                        if_else(
                                                            is_ty("System.Byte"),
                                                            p1(P::IntToStr, var("_val")),
                                                            if_else(
                                                                is_ty("System.UInt16"),
                                                                p1(P::IntToStr, var("_val")),
                                                                str_lit(""),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let obj_body = if_else(p2(P::Eq, var("_kind"), int(0)), str_lit(""), named);
            let alt = FrontendAlt {
                tag: super::TAG_OBJECT,
                ctor_name: super::boxes::OBJECT.to_owned(),
                bindings: super::boxes::FIELDS
                    .iter()
                    .zip(["_kind", "_ty", "_shown", "_val"])
                    .map(|(_, n)| n.to_owned())
                    .collect(),
                body: obj_body,
            };
            let body = if_else(
                Self::is_null_str("x"),
                str_lit(""),
                case_expr(
                    var("x"),
                    vec![alt],
                    Some(app(&null_to_empty, vec![var("x")])),
                ),
            );
            ctx.define(name, &["x"], body);
        })
    }

    pub(super) fn concat_item(
        &mut self,
        expr: FrontendExpr,
        ty: Option<&Ty>,
        is_string: bool,
    ) -> Result<FrontendExpr, String> {
        if matches!(expr, FrontendExpr::StrLit(_)) {
            return Ok(expr);
        }
        match ty.filter(|t| is_determined(t)) {
            Some(t) if *t == Ty::con(OBJ) => {
                let helper = self.object_to_str();
                Ok(app(helper, vec![expr]))
            }
            Some(t) if *t == Ty::con(STRING) => {
                let helper = self.null_to_empty();
                Ok(app(helper, vec![expr]))
            }
            Some(t) if *t == Ty::con(STRING_BUILDER) => Ok(p1(P::RefGet, expr)),
            Some(t) => self.string_of("String.Concat", "", TypedExpr::scalar(expr).of_type(t)),
            None if is_string => {
                let helper = self.null_to_empty();
                Ok(app(helper, vec![expr]))
            }
            None => {
                let helper = self.null_to_empty();
                Ok(app(helper, vec![expr]))
            }
        }
    }

    fn concat_fields(
        &mut self,
        fields: Vec<FrontendExpr>,
        tys: &[Ty],
    ) -> Result<FrontendExpr, String> {
        let mut iter = fields.into_iter().enumerate();
        let Some((_, first)) = iter.next() else {
            return Ok(str_lit(""));
        };
        let mut acc = self.concat_item(first, tys.first(), false)?;
        for (idx, field) in iter {
            let piece = self.concat_item(field, tys.get(idx), false)?;
            acc = append(acc, piece);
        }
        Ok(acc)
    }

    /// `String.Concat(values)` or `String.Concat(a, b, ...)`.
    pub(super) fn string_concat(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(node, "unsupported call of `String.Concat`"));
        };
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let part_tys: Vec<Ty> = parts.into_iter().cloned().collect();
        let expr = match (&arg.expr, part_tys.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2 | TAG_TUPLE3 | TAG_TUPLE4,
                    fields,
                    ..
                },
                _,
            ) if (2..=4).contains(&fields.len()) => {
                self.concat_fields(fields.clone(), &part_tys)?
            }
            (_, n @ 2..=4) => {
                let (tag, ctor) = match n {
                    2 => (TAG_TUPLE2, "_Tuple2"),
                    3 => (TAG_TUPLE3, "_Tuple3"),
                    _ => (TAG_TUPLE4, "_Tuple4"),
                };
                let binds: Vec<String> = (0..n)
                    .map(|i| self.fresh.fresh(&format!("_cs{i}")))
                    .collect();
                let vars = binds.iter().map(var).collect();
                let body = self.concat_fields(vars, &part_tys)?;
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: ctor.to_owned(),
                        bindings: binds,
                        body,
                    }],
                    None,
                )
            }
            _ if arg.is_string || arg.ty.as_ref() == Some(&Ty::con(STRING)) => {
                self.concat_item(arg.expr.clone(), arg.ty.as_ref(), arg.is_string)?
            }
            _ => self.join_values(
                str_lit(""),
                Some(&Ty::con(STRING)),
                arg.expr.clone(),
                arg.ty.as_ref(),
            )?,
        };
        Ok(TypedExpr::string(expr).of_type(&Ty::con(STRING)))
    }

    /// `System.String(chars: char[])` or `System.String(chars: char[], startIndex: int, length: int)`.
    pub(super) fn new_system_string(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(node, "unsupported call of `System.String`"));
        };
        let loop_fn = self.runtime("string_from_chars_slice", |ctx, name| {
            let loop_name = format!("{name}__loop");
            ctx.define(
                &loop_name,
                &["arr", "i", "end", "acc"],
                if_else(
                    p2(P::Ge, var("i"), var("end")),
                    var("acc"),
                    app(
                        &loop_name,
                        vec![
                            var("arr"),
                            p2(P::Add, var("i"), int(1)),
                            var("end"),
                            append(
                                var("acc"),
                                p1(P::CharToStr, p2(P::ArrayGet, var("arr"), var("i"))),
                            ),
                        ],
                    ),
                ),
            );
            let is_null = if_else(
                p1(P::ExactIsSmall, var("arr")),
                p2(P::Eq, var("arr"), int(0)),
                bool_lit(false),
            );
            let len = p1(P::ArrayLen, var("arr"));
            let out_of_range = exceptions::raise(
                "System.ArgumentOutOfRangeException",
                str_lit("StartIndex and length must refer to a location within the string."),
            );
            let bad_bounds = if_else(
                p2(P::Lt, var("start"), int(0)),
                bool_lit(true),
                if_else(
                    p2(P::Lt, var("count"), int(0)),
                    bool_lit(true),
                    p2(P::Gt, var("start"), p2(P::Sub, var("n"), var("count"))),
                ),
            );
            let body = if_else(
                is_null,
                exceptions::raise(
                    "System.ArgumentNullException",
                    str_lit("Value cannot be null. (Parameter 'value')"),
                ),
                let_in(
                    "n",
                    len,
                    if_else(
                        bad_bounds,
                        out_of_range,
                        app(
                            &loop_name,
                            vec![
                                var("arr"),
                                var("start"),
                                p2(P::Add, var("start"), var("count")),
                                str_lit(""),
                            ],
                        ),
                    ),
                ),
            );
            ctx.define(name, &["arr", "start", "count"], body);
        });
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let expr = match (&arg.expr, parts.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE3,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 3 => app(&loop_fn, fields.clone()),
            (_, 3) => {
                let [arr, start, count] =
                    ["_ssa", "_ssstart", "_sscount"].map(|n| self.fresh.fresh(n));
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE3,
                        ctor_name: "_Tuple3".to_owned(),
                        bindings: vec![arr.clone(), start.clone(), count.clone()],
                        body: app(&loop_fn, vec![var(arr), var(start), var(count)]),
                    }],
                    None,
                )
            }
            _ if arg.is_array
                || arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, ARRAY))
                    .is_some() =>
            {
                let av = self.fresh.fresh("_ssa");
                let is_null = if_else(
                    p1(P::ExactIsSmall, var(&av)),
                    p2(P::Eq, var(&av), int(0)),
                    bool_lit(false),
                );
                let body = if_else(
                    is_null,
                    str_lit(""),
                    app(&loop_fn, vec![var(&av), int(0), p1(P::ArrayLen, var(&av))]),
                );
                let_in(av, arg.expr.clone(), body)
            }
            _ => return Err(error_at(node, "unsupported call of `System.String`")),
        };
        Ok(TypedExpr::string(expr).of_type(&Ty::con(STRING)))
    }

    /// `new StringBuilder(...)` or `Text.StringBuilder(...)`.
    pub(super) fn new_string_builder(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let init = match args.as_slice() {
            [] => str_lit(""),
            [arg] => {
                let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
                match (&arg.expr, parts.as_slice()) {
                    (
                        FrontendExpr::MakeCon {
                            tag: TAG_TUPLE2,
                            fields,
                            ..
                        },
                        _,
                    ) if fields.len() == 2 => {
                        self.concat_item(fields[0].clone(), parts.first().copied(), false)?
                    }
                    (_, [s_ty, _]) => {
                        let [s, cap] = ["_sbs", "_sbcap"].map(|n| self.fresh.fresh(n));
                        let init_s = self.concat_item(var(&s), Some(*s_ty), false)?;
                        case_expr(
                            arg.expr.clone(),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec![s, cap],
                                body: init_s,
                            }],
                            None,
                        )
                    }
                    _ if arg.is_string || arg.ty.as_ref() == Some(&Ty::con(STRING)) => {
                        self.concat_item(arg.expr.clone(), arg.ty.as_ref(), arg.is_string)?
                    }
                    _ => str_lit(""),
                }
            }
            _ => return Err(error_at(node, "unsupported call of `StringBuilder`")),
        };
        Ok(TypedExpr::scalar(p1(P::RefNew, init)).of_type(&Ty::con(STRING_BUILDER)))
    }

    /// `sb.Append(...)` or `sb.AppendLine(...)`.
    pub(super) fn string_builder_append(
        &mut self,
        recv: TypedExpr,
        arg: TypedExpr,
        add_newline: bool,
    ) -> Result<TypedExpr, String> {
        let rv = self.fresh.fresh("_sb");
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let part_tys: Vec<Ty> = parts.into_iter().cloned().collect();
        let piece = match (&arg.expr, part_tys.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE3,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 3 && !add_newline => {
                let s = self.concat_item(fields[0].clone(), part_tys.first(), false)?;
                mimoid_lang_common::ir::prim(
                    P::StrSlice,
                    vec![s, fields[1].clone(), fields[2].clone()],
                )
            }
            (_, 3) if !add_newline => {
                let [s, start, count] =
                    ["_sbs", "_sbstart", "_sbcount"].map(|n| self.fresh.fresh(n));
                let s_expr = self.concat_item(var(&s), part_tys.first(), false)?;
                let body = mimoid_lang_common::ir::prim(
                    P::StrSlice,
                    vec![s_expr, var(&start), var(&count)],
                );
                case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE3,
                        ctor_name: "_Tuple3".to_owned(),
                        bindings: vec![s, start, count],
                        body,
                    }],
                    None,
                )
            }
            (FrontendExpr::MakeCon { tag: 0, fields, .. }, _)
                if fields.is_empty() && add_newline =>
            {
                str_lit("")
            }
            _ if arg.ty.as_ref() == Some(&Ty::con(UNIT)) && add_newline => str_lit(""),
            _ => self.concat_item(arg.expr.clone(), arg.ty.as_ref(), arg.is_string)?,
        };
        let piece = if add_newline {
            append(piece, str_lit("\n"))
        } else {
            piece
        };
        let next = append(p1(P::RefGet, var(&rv)), piece);
        let ignored = self.fresh.fresh("_sbset");
        let body = let_in(ignored, p2(P::RefSet, var(&rv), next), var(&rv));
        Ok(TypedExpr::scalar(let_in(rv, recv.expr, body)).of_type(&Ty::con(STRING_BUILDER)))
    }

    /// `sb.ToString()`.
    pub(super) fn string_builder_to_string(&mut self, recv: TypedExpr) -> TypedExpr {
        TypedExpr::string(p1(P::RefGet, recv.expr)).of_type(&Ty::con(STRING))
    }

    /// `sb.Clear()`.
    pub(super) fn string_builder_clear(&mut self, recv: TypedExpr) -> TypedExpr {
        let rv = self.fresh.fresh("_sb");
        let ignored = self.fresh.fresh("_sbclr");
        let body = let_in(ignored, p2(P::RefSet, var(&rv), str_lit("")), var(&rv));
        TypedExpr::scalar(let_in(rv, recv.expr, body)).of_type(&Ty::con(STRING_BUILDER))
    }

    /// `sb.Length`.
    pub(super) fn string_builder_length(&mut self, recv: TypedExpr) -> TypedExpr {
        TypedExpr::scalar(p1(P::StrLen, p1(P::RefGet, recv.expr))).of_type(&Ty::con(INT))
    }

    /// `sb.Remove(startIndex, length)`.
    pub(super) fn string_builder_remove(&mut self, recv: TypedExpr, arg: TypedExpr) -> TypedExpr {
        let [rv, sv, iv, lv] = ["_sbr", "_sbs", "_sbi", "_sbl"].map(|n| self.fresh.fresh(n));
        let cur = p1(P::RefGet, var(&rv));
        let total = p1(P::StrLen, var(&sv));
        let prefix = mimoid_lang_common::ir::prim(P::StrSlice, vec![var(&sv), int(0), var(&iv)]);
        let end = p2(P::Add, var(&iv), var(&lv));
        let suffix_len = p2(P::Sub, total, end.clone());
        let suffix = mimoid_lang_common::ir::prim(P::StrSlice, vec![var(&sv), end, suffix_len]);
        let next = append(prefix, suffix);
        let ignored = self.fresh.fresh("_sbset");
        let update = let_in(
            sv,
            cur,
            let_in(ignored, p2(P::RefSet, var(&rv), next), var(&rv)),
        );
        let unpacked = case_expr(
            arg.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![iv, lv],
                body: update,
            }],
            None,
        );
        TypedExpr::scalar(let_in(rv, recv.expr, unpacked)).of_type(&Ty::con(STRING_BUILDER))
    }

    /// `new System.IO.StringReader(s)`.
    pub(super) fn new_string_reader(&mut self, arg: TypedExpr) -> TypedExpr {
        let pair = make_con(TAG_TUPLE2, "_Tuple2", vec![arg.expr, p1(P::RefNew, int(0))]);
        TypedExpr::scalar(pair).of_type(&Ty::con(TEXT_READER))
    }

    /// `r.Peek()` or `r.Read()` on `System.IO.TextReader` (`StringReader`).
    pub(super) fn text_reader_step(&mut self, recv: TypedExpr, advance: bool) -> TypedExpr {
        let [sv, pos_ref, pos, ch] = ["_trs", "_trr", "_trp", "_trc"].map(|n| self.fresh.fresh(n));
        let read_ch = p2(P::StrByteAt, var(&sv), var(&pos));
        let hit = if advance {
            let ignored = self.fresh.fresh("_tri");
            let next_pos = p2(P::Add, var(&pos), int(1));
            let_in(
                &ch,
                read_ch,
                let_in(ignored, p2(P::RefSet, var(&pos_ref), next_pos), var(&ch)),
            )
        } else {
            read_ch
        };
        let body = let_in(
            &pos,
            p1(P::RefGet, var(&pos_ref)),
            if_else(p2(P::Lt, var(&pos), p1(P::StrLen, var(&sv))), hit, int(-1)),
        );
        let unpacked = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![sv, pos_ref],
                body,
            }],
            None,
        );
        TypedExpr::scalar(unpacked).of_type(&Ty::con(INT))
    }

    /// `String.IsNullOrEmpty(s)`.
    pub(super) fn string_is_null_or_empty_expr(&mut self, arg: TypedExpr) -> TypedExpr {
        let sv = self.fresh.fresh("_sne");
        let body = if_else(
            Self::is_null_str(&sv),
            bool_lit(true),
            p2(P::Eq, p1(P::StrLen, var(&sv)), int(0)),
        );
        TypedExpr::scalar(let_in(sv, arg.expr, body)).of_type(&Ty::con(BOOL))
    }

    /// `Char.GetUnicodeCategory(c)` over BMP UTF-16 code units.
    pub(super) fn char_get_unicode_category_expr(&mut self, arg: TypedExpr) -> TypedExpr {
        const TABLE: &str = include_str!("unicode_cat.txt");
        const RUNS: i64 = (TABLE.len() / 10) as i64;
        let search = self.runtime("char_unicode_category", |ctx, name| {
            let tbl = "_tbl";
            let nibble = |off: i64| {
                p2(
                    P::Sub,
                    p2(P::StrByteAt, var(tbl), p2(P::Add, var("base"), int(off))),
                    int(48),
                )
            };
            let u16_at = |off: i64| {
                let b0 = p2(P::Mul, nibble(off), int(4096));
                let b1 = p2(P::Mul, nibble(off + 1), int(256));
                let b2 = p2(P::Mul, nibble(off + 2), int(16));
                let b3 = nibble(off + 3);
                p2(P::Add, p2(P::Add, b0, b1), p2(P::Add, b2, b3))
            };
            let u8_at = |off: i64| p2(P::Add, p2(P::Mul, nibble(off), int(16)), nibble(off + 1));
            let helper = ctx.fresh.fresh("_uc_bsearch");
            let mid = p2(P::Div, p2(P::Add, var("lo"), var("hi")), int(2));
            let step = let_in(
                "mid",
                mid,
                let_in(
                    "base",
                    p2(P::Mul, var("mid"), int(10)),
                    let_in(
                        "start",
                        u16_at(0),
                        if_else(
                            p2(P::Lt, var("cp"), var("start")),
                            app(
                                &helper,
                                vec![
                                    var(tbl),
                                    var("cp"),
                                    var("lo"),
                                    p2(P::Sub, var("mid"), int(1)),
                                ],
                            ),
                            let_in(
                                "stop",
                                u16_at(4),
                                if_else(
                                    p2(P::Gt, var("cp"), var("stop")),
                                    app(
                                        &helper,
                                        vec![
                                            var(tbl),
                                            var("cp"),
                                            p2(P::Add, var("mid"), int(1)),
                                            var("hi"),
                                        ],
                                    ),
                                    u8_at(8),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let bsearch_body = if_else(p2(P::Gt, var("lo"), var("hi")), int(29), step);
            ctx.funcs.borrow_mut().push(simple_fn(
                helper.clone(),
                false,
                vec![
                    tbl.to_owned(),
                    "cp".to_owned(),
                    "lo".to_owned(),
                    "hi".to_owned(),
                ],
                bsearch_body,
            ));
            let body = app(
                helper,
                vec![str_lit(TABLE), var("c"), int(0), int(RUNS - 1)],
            );
            ctx.define(name, &["c"], body);
        });
        TypedExpr::scalar(app(search, vec![arg.expr])).of_type(&Ty::con(UNICODE_CATEGORY))
    }

    /// `Char.ToUpperInvariant(c)` (`upper = true`) or `Char.ToLowerInvariant(c)` (`upper = false`).
    pub(super) fn char_change_case_expr(&mut self, upper: bool, arg: TypedExpr) -> TypedExpr {
        let (lo, hi, delta) = if upper { (97, 122, -32) } else { (65, 90, 32) };
        let cv = self.fresh.fresh("_ch");
        let in_range = if_else(
            p2(P::Ge, var(&cv), int(lo)),
            p2(P::Le, var(&cv), int(hi)),
            bool_lit(false),
        );
        let mapped = if_else(in_range, p2(P::Add, var(&cv), int(delta)), var(&cv));
        TypedExpr::scalar(let_in(cv, arg.expr, mapped)).of_type(&Ty::con(CHAR))
    }

    fn char_in_range(cv: &str, lo: i64, hi: i64) -> FrontendExpr {
        if_else(
            p2(P::Ge, var(cv), int(lo)),
            p2(P::Le, var(cv), int(hi)),
            bool_lit(false),
        )
    }

    /// `Char.IsLetterOrDigit` / `IsLetter` / `IsDigit` / `IsUpper` / `IsLower` / `IsWhiteSpace`.
    pub(super) fn char_predicate_expr(&mut self, pred: &str, arg: TypedExpr) -> TypedExpr {
        let cv = self.fresh.fresh("_ch");
        let is_upper = || Self::char_in_range(&cv, 65, 90);
        let is_lower = || Self::char_in_range(&cv, 97, 122);
        let is_digit = || Self::char_in_range(&cv, 48, 57);
        let body = match pred {
            "IsUpper" => is_upper(),
            "IsLower" => is_lower(),
            "IsDigit" => is_digit(),
            "IsLetter" => if_else(is_upper(), bool_lit(true), is_lower()),
            "IsLetterOrDigit" => if_else(
                is_upper(),
                bool_lit(true),
                if_else(is_lower(), bool_lit(true), is_digit()),
            ),
            "IsControl" => if_else(
                Self::char_in_range(&cv, 0, 31),
                bool_lit(true),
                Self::char_in_range(&cv, 127, 159),
            ),
            _ => Self::is_ascii_ws(&cv),
        };
        TypedExpr::scalar(let_in(cv, arg.expr, body)).of_type(&Ty::con(BOOL))
    }

    /// `Boolean.TryParse(s)` returning `(bool * bool)`.
    pub(super) fn boolean_try_parse_expr(&mut self, arg: TypedExpr) -> TypedExpr {
        let trim_name = self.split_trim_ascii();
        let eq_ci = self.string_equals_ignore_case();
        let helper = self.runtime("boolean_try_parse", |ctx, name| {
            let pair = |ok: bool, val: bool| {
                make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(ok), bool_lit(val)])
            };
            let trimmed = app(&trim_name, vec![var("s")]);
            let parsed = let_in(
                "t",
                trimmed,
                if_else(
                    app(&eq_ci, vec![var("t"), str_lit("true")]),
                    pair(true, true),
                    if_else(
                        app(&eq_ci, vec![var("t"), str_lit("false")]),
                        pair(true, false),
                        pair(false, false),
                    ),
                ),
            );
            let body = if_else(Self::is_null_str("s"), pair(false, false), parsed);
            ctx.define(name, &["s"], body);
        });
        let ret_ty = tuple(vec![Ty::con(BOOL), Ty::con(BOOL)]);
        TypedExpr::scalar(app(helper, vec![arg.expr])).of_type(&ret_ty)
    }

    /// Dispatch `<Primitive>.TryParse(s)` returning `(bool * <target>)`.
    pub(super) fn try_parse_expr(&mut self, target: &'static str, arg: TypedExpr) -> TypedExpr {
        match target {
            BOOL => self.boolean_try_parse_expr(arg),
            CHAR => self.char_try_parse_expr(arg),
            FLOAT | FLOAT32 => self.float_try_parse_expr(target, arg),
            _ => self.int_try_parse_expr(target, arg),
        }
    }

    /// `Char.TryParse(s)` returning `(bool * char)`.
    fn char_try_parse_expr(&mut self, arg: TypedExpr) -> TypedExpr {
        let sv = self.fresh.fresh("_cps");
        let ok = if_else(
            Self::is_null_str(&sv),
            bool_lit(false),
            p2(P::Eq, p1(P::StrLen, var(&sv)), int(1)),
        );
        let body = if_else(
            ok,
            make_con(
                TAG_TUPLE2,
                "_Tuple2",
                vec![bool_lit(true), p2(P::StrByteAt, var(&sv), int(0))],
            ),
            make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(false), int(0)]),
        );
        let ret_ty = tuple(vec![Ty::con(BOOL), Ty::con(CHAR)]);
        TypedExpr::scalar(let_in(sv, arg.expr, body)).of_type(&ret_ty)
    }

    /// `<IntType>.TryParse(s)` returning `(bool * <target>)`.
    /// Accepts optional leading/trailing ASCII whitespace, optional `+`/`-`, and decimal digits.
    fn int_try_parse_expr(&mut self, target: &'static str, arg: TypedExpr) -> TypedExpr {
        let (bits, signed): (u32, bool) = match target {
            "sbyte" => (8, true),
            "byte" => (8, false),
            "int16" => (16, true),
            "uint16" => (16, false),
            INT => (32, true),
            "uint32" => (32, false),
            "int64" => (64, true),
            "uint64" => (64, false),
            _ => unreachable!("unexpected integer TryParse target: {target}"),
        };
        let trim_name = self.split_trim_ascii();
        let key = format!("int_try_parse_{target}");
        let helper = self.runtime(&key, |ctx, name| {
            let scan_name = format!("{name}__scan");
            let fail = || make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(false), int(0)]);
            let ok = |v: FrontendExpr| make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(true), v]);
            let limit: i64 = 1_i64 << 32;
            let scan_body = if_else(
                p2(P::Ge, var("i"), var("n")),
                make_con(TAG_TUPLE3, "_Tuple3", vec![var("i"), var("hi"), var("lo")]),
                let_in(
                    "b",
                    p2(P::StrByteAt, var("t"), var("i")),
                    if_else(
                        if_else(
                            p2(P::Ge, var("b"), int(48)),
                            p2(P::Le, var("b"), int(57)),
                            bool_lit(false),
                        ),
                        let_in(
                            "d",
                            p2(P::Sub, var("b"), int(48)),
                            let_in(
                                "l",
                                p2(P::Add, p2(P::Mul, var("lo"), int(10)), var("d")),
                                let_in(
                                    "h",
                                    p2(
                                        P::Add,
                                        p2(P::Mul, var("hi"), int(10)),
                                        p2(P::Div, var("l"), int(limit)),
                                    ),
                                    let_in(
                                        "nh",
                                        if_else(
                                            p2(P::Ge, var("h"), int(limit)),
                                            int(limit),
                                            var("h"),
                                        ),
                                        app(
                                            &scan_name,
                                            vec![
                                                var("t"),
                                                var("n"),
                                                p2(P::Add, var("i"), int(1)),
                                                var("nh"),
                                                p2(P::Mod, var("l"), int(limit)),
                                            ],
                                        ),
                                    ),
                                ),
                            ),
                        ),
                        make_con(TAG_TUPLE3, "_Tuple3", vec![var("i"), var("hi"), var("lo")]),
                    ),
                ),
            );
            ctx.define(&scan_name, &["t", "n", "i", "hi", "lo"], scan_body);

            let bits_val = || p2(P::Add, p2(P::Mul, var("hi"), int(limit)), var("lo"));
            let checked = if signed {
                let (max_pos, max_neg): (i64, i64) = match bits {
                    8 => (i64::from(i8::MAX), 128),
                    16 => (i64::from(i16::MAX), 32_768),
                    32 => (i64::from(i32::MAX), 2_147_483_648),
                    _ => (0, 0),
                };
                if bits == 64 {
                    let half: i64 = 1_i64 << 31;
                    if_else(
                        var("neg"),
                        if_else(
                            if_else(
                                p2(P::Lt, var("hi"), int(half)),
                                bool_lit(true),
                                if_else(
                                    p2(P::Eq, var("hi"), int(half)),
                                    p2(P::Eq, var("lo"), int(0)),
                                    bool_lit(false),
                                ),
                            ),
                            ok(p2(P::Sub, int(0), bits_val())),
                            fail(),
                        ),
                        if_else(p2(P::Lt, var("hi"), int(half)), ok(bits_val()), fail()),
                    )
                } else {
                    if_else(
                        var("neg"),
                        if_else(
                            if_else(
                                p2(P::Eq, var("hi"), int(0)),
                                p2(P::Le, var("lo"), int(max_neg)),
                                bool_lit(false),
                            ),
                            ok(p2(P::Sub, int(0), var("lo"))),
                            fail(),
                        ),
                        if_else(
                            if_else(
                                p2(P::Eq, var("hi"), int(0)),
                                p2(P::Le, var("lo"), int(max_pos)),
                                bool_lit(false),
                            ),
                            ok(var("lo")),
                            fail(),
                        ),
                    )
                }
            } else if bits == 64 {
                if_else(
                    var("neg"),
                    if_else(
                        if_else(
                            p2(P::Eq, var("hi"), int(0)),
                            p2(P::Eq, var("lo"), int(0)),
                            bool_lit(false),
                        ),
                        ok(int(0)),
                        fail(),
                    ),
                    if_else(p2(P::Lt, var("hi"), int(limit)), ok(bits_val()), fail()),
                )
            } else {
                let max_pos: i64 = (1_i64 << bits) - 1;
                if_else(
                    var("neg"),
                    if_else(
                        if_else(
                            p2(P::Eq, var("hi"), int(0)),
                            p2(P::Eq, var("lo"), int(0)),
                            bool_lit(false),
                        ),
                        ok(int(0)),
                        fail(),
                    ),
                    if_else(
                        if_else(
                            p2(P::Eq, var("hi"), int(0)),
                            p2(P::Le, var("lo"), int(max_pos)),
                            bool_lit(false),
                        ),
                        ok(var("lo")),
                        fail(),
                    ),
                )
            };

            let parse_trimmed = let_in(
                "n",
                p1(P::StrLen, var("t")),
                if_else(
                    p2(P::Eq, var("n"), int(0)),
                    fail(),
                    let_in(
                        "b0",
                        p2(P::StrByteAt, var("t"), int(0)),
                        let_in(
                            "neg",
                            p2(P::Eq, var("b0"), int(45)),
                            let_in(
                                "start",
                                if_else(
                                    if_else(
                                        var("neg"),
                                        bool_lit(true),
                                        p2(P::Eq, var("b0"), int(43)),
                                    ),
                                    int(1),
                                    int(0),
                                ),
                                if_else(
                                    p2(P::Ge, var("start"), var("n")),
                                    fail(),
                                    case_expr(
                                        app(
                                            &scan_name,
                                            vec![var("t"), var("n"), var("start"), int(0), int(0)],
                                        ),
                                        vec![FrontendAlt {
                                            tag: TAG_TUPLE3,
                                            ctor_name: "_Tuple3".to_owned(),
                                            bindings: vec![
                                                "last".to_owned(),
                                                "hi".to_owned(),
                                                "lo".to_owned(),
                                            ],
                                            body: if_else(
                                                if_else(
                                                    p2(P::Eq, var("last"), var("start")),
                                                    bool_lit(true),
                                                    p2(P::Ne, var("last"), var("n")),
                                                ),
                                                fail(),
                                                checked,
                                            ),
                                        }],
                                        None,
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let body = if_else(
                Self::is_null_str("s"),
                fail(),
                let_in("t", app(&trim_name, vec![var("s")]), parse_trimmed),
            );
            ctx.define(name, &["s"], body);
        });
        let ret_ty = tuple(vec![Ty::con(BOOL), Ty::con(target)]);
        TypedExpr::scalar(app(helper, vec![arg.expr])).of_type(&ret_ty)
    }

    /// `Double.TryParse(s)` / `Single.TryParse(s)` returning `(bool * float|float32)`.
    /// Strictly validates optional ASCII whitespace, optional sign, decimal/exponent syntax or
    /// case-insensitive `Infinity`/`NaN` (no underscores), then decodes via `read_number`.
    fn float_try_parse_expr(&mut self, target: &'static str, arg: TypedExpr) -> TypedExpr {
        let trim_name = self.split_trim_ascii();
        let eq_ci = self.string_equals_ignore_case();
        let read_num = self.number_reader();
        let is_single = target == FLOAT32;
        let single_fn = if is_single {
            Some(self.round_to_single(var("val")))
        } else {
            None
        };
        let key = if is_single {
            "single_try_parse"
        } else {
            "double_try_parse"
        };
        let helper = self.runtime(key, |ctx, name| {
            let digits_name = format!("{name}__digits");
            let is_digit = |bv: &str| {
                if_else(
                    p2(P::Ge, var(bv), int(48)),
                    p2(P::Le, var(bv), int(57)),
                    bool_lit(false),
                )
            };
            ctx.define(
                &digits_name,
                &["t", "n", "i"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    var("i"),
                    let_in(
                        "b",
                        p2(P::StrByteAt, var("t"), var("i")),
                        if_else(
                            is_digit("b"),
                            app(&digits_name, vec![var("t"), var("n"), p2(P::Add, var("i"), int(1))]),
                            var("i"),
                        ),
                    ),
                ),
            );
            let fail = || {
                make_con(
                    TAG_TUPLE2,
                    "_Tuple2",
                    vec![bool_lit(false), float_lit(0.0)],
                )
            };
            let decode = |norm: FrontendExpr| {
                case_expr(
                    app(&read_num, vec![norm]),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec!["_fk".to_owned(), "val".to_owned()],
                        body: make_con(
                            TAG_TUPLE2,
                            "_Tuple2",
                            vec![
                                bool_lit(true),
                                single_fn.clone().unwrap_or_else(|| var("val")),
                            ],
                        ),
                    }],
                    None,
                )
            };
            let at = |idx: FrontendExpr| {
                if_else(
                    p2(P::Lt, idx.clone(), var("n")),
                    p2(P::StrByteAt, var("t"), idx),
                    int(0),
                )
            };
            let numeric = let_in(
                "b0",
                p2(P::StrByteAt, var("t"), int(0)),
                let_in(
                    "neg",
                    p2(P::Eq, var("b0"), int(45)),
                    let_in(
                        "whole",
                        if_else(
                            if_else(
                                var("neg"),
                                bool_lit(true),
                                p2(P::Eq, var("b0"), int(43)),
                            ),
                            int(1),
                            int(0),
                        ),
                        let_in(
                            "point",
                            app(&digits_name, vec![var("t"), var("n"), var("whole")]),
                            let_in(
                                "has_dot",
                                p2(P::Eq, at(var("point")), int(46)),
                                let_in(
                                    "frac",
                                    if_else(
                                        var("has_dot"),
                                        app(
                                            &digits_name,
                                            vec![
                                                var("t"),
                                                var("n"),
                                                p2(P::Add, var("point"), int(1)),
                                            ],
                                        ),
                                        var("point"),
                                    ),
                                    let_in(
                                        "ndigits",
                                        if_else(
                                            var("has_dot"),
                                            p2(
                                                P::Sub,
                                                p2(P::Sub, var("frac"), var("whole")),
                                                int(1),
                                            ),
                                            p2(P::Sub, var("frac"), var("whole")),
                                        ),
                                        let_in(
                                            "ec",
                                            at(var("frac")),
                                            let_in(
                                                "is_e",
                                                if_else(
                                                    p2(P::Eq, var("ec"), int(101)),
                                                    bool_lit(true),
                                                    p2(P::Eq, var("ec"), int(69)),
                                                ),
                                                let_in(
                                                    "ec1",
                                                    at(p2(P::Add, var("frac"), int(1))),
                                                    let_in(
                                                        "exp_start",
                                                        if_else(
                                                            if_else(
                                                                var("is_e"),
                                                                if_else(
                                                                    p2(P::Eq, var("ec1"), int(43)),
                                                                    bool_lit(true),
                                                                    p2(P::Eq, var("ec1"), int(45)),
                                                                ),
                                                                bool_lit(false),
                                                            ),
                                                            p2(P::Add, var("frac"), int(2)),
                                                            p2(P::Add, var("frac"), int(1)),
                                                        ),
                                                        let_in(
                                                            "exp_end",
                                                            if_else(
                                                                var("is_e"),
                                                                app(
                                                                    &digits_name,
                                                                    vec![
                                                                        var("t"),
                                                                        var("n"),
                                                                        var("exp_start"),
                                                                    ],
                                                                ),
                                                                var("frac"),
                                                            ),
                                                            let_in(
                                                                "valid_exp",
                                                                if_else(
                                                                    var("is_e"),
                                                                    p2(
                                                                        P::Gt,
                                                                        var("exp_end"),
                                                                        var("exp_start"),
                                                                    ),
                                                                    bool_lit(true),
                                                                ),
                                                                if_else(
                                                                    if_else(
                                                                        p2(
                                                                            P::Gt,
                                                                            var("ndigits"),
                                                                            int(0),
                                                                        ),
                                                                        if_else(
                                                                            var("valid_exp"),
                                                                            p2(
                                                                                P::Eq,
                                                                                var("exp_end"),
                                                                                var("n"),
                                                                            ),
                                                                            bool_lit(false),
                                                                        ),
                                                                        bool_lit(false),
                                                                    ),
                                                                    decode(if_else(
                                                                        var("is_e"),
                                                                        var("t"),
                                                                        p2(
                                                                            P::Append,
                                                                            var("t"),
                                                                            str_lit("e0"),
                                                                        ),
                                                                    )),
                                                                    let_in(
                                                                        "word",
                                                                        mimoid_lang_common::ir::prim(
                                                                            P::StrSlice,
                                                                            vec![
                                                                                var("t"),
                                                                                var("whole"),
                                                                                p2(
                                                                                    P::Sub,
                                                                                    var("n"),
                                                                                    var("whole"),
                                                                                ),
                                                                            ],
                                                                        ),
                                                                        if_else(
                                                                            app(
                                                                                &eq_ci,
                                                                                vec![
                                                                                    var("word"),
                                                                                    str_lit(
                                                                                        "infinity",
                                                                                    ),
                                                                                ],
                                                                            ),
                                                                            decode(if_else(
                                                                                var("neg"),
                                                                                str_lit("-inf.0"),
                                                                                str_lit("+inf.0"),
                                                                            )),
                                                                            if_else(
                                                                                app(
                                                                                    &eq_ci,
                                                                                    vec![
                                                                                        var("word"),
                                                                                        str_lit(
                                                                                            "nan",
                                                                                        ),
                                                                                    ],
                                                                                ),
                                                                                decode(str_lit(
                                                                                    "+nan.0",
                                                                                )),
                                                                                fail(),
                                                                            ),
                                                                        ),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let body = if_else(
                Self::is_null_str("s"),
                fail(),
                let_in(
                    "t",
                    app(&trim_name, vec![var("s")]),
                    let_in(
                        "n",
                        p1(P::StrLen, var("t")),
                        if_else(p2(P::Eq, var("n"), int(0)), fail(), numeric),
                    ),
                ),
            );
            ctx.define(name, &["s"], body);
        });
        let ret_ty = tuple(vec![Ty::con(BOOL), Ty::con(target)]);
        TypedExpr::scalar(app(helper, vec![arg.expr])).of_type(&ret_ty)
    }

    /// `sign x` / `Operators.sign x`.
    pub(super) fn sign_expr(&mut self, arg: TypedExpr) -> TypedExpr {
        let xv = self.fresh.fresh("_sgn");
        let body = if arg.is_float {
            let nan_err = exceptions::raise(
                "System.ArithmeticException",
                str_lit("Function does not accept floating point Not-a-Number values."),
            );
            if_else(
                p2(P::FNe, var(&xv), var(&xv)),
                nan_err,
                if_else(
                    p2(P::FGt, var(&xv), mimoid_lang_common::ir::float_lit(0.0)),
                    int(1),
                    if_else(
                        p2(P::FLt, var(&xv), mimoid_lang_common::ir::float_lit(0.0)),
                        int(-1),
                        int(0),
                    ),
                ),
            )
        } else if arg.ty.as_ref().is_some_and(|t| {
            matches!(
                t.head_con(),
                Some("byte" | "uint16" | "uint32" | "uint64" | "unativeint")
            )
        }) {
            if_else(p2(P::Eq, var(&xv), int(0)), int(0), int(1))
        } else {
            if_else(
                p2(P::Gt, var(&xv), int(0)),
                int(1),
                if_else(p2(P::Lt, var(&xv), int(0)), int(-1), int(0)),
            )
        };
        TypedExpr::scalar(let_in(xv, arg.expr, body)).of_type(&Ty::con(INT))
    }

    /// `Double.IsNaN` / `Double.IsInfinity` / `Double.IsPositiveInfinity` /
    /// `Double.IsNegativeInfinity`.
    pub(super) fn double_predicate_expr(&mut self, pred: &str, arg: TypedExpr) -> TypedExpr {
        let xv = self.fresh.fresh("_dv");
        let body = match pred {
            "IsNaN" => p2(P::FNe, var(&xv), var(&xv)),
            "IsPositiveInfinity" => p2(
                P::FEq,
                var(&xv),
                mimoid_lang_common::ir::float_lit(f64::INFINITY),
            ),
            "IsNegativeInfinity" => p2(
                P::FEq,
                var(&xv),
                mimoid_lang_common::ir::float_lit(f64::NEG_INFINITY),
            ),
            _ => if_else(
                p2(
                    P::FEq,
                    var(&xv),
                    mimoid_lang_common::ir::float_lit(f64::INFINITY),
                ),
                bool_lit(true),
                p2(
                    P::FEq,
                    var(&xv),
                    mimoid_lang_common::ir::float_lit(f64::NEG_INFINITY),
                ),
            ),
        };
        TypedExpr::scalar(let_in(xv, arg.expr, body)).of_type(&Ty::con(BOOL))
    }

    pub(super) fn is_ascii_ws(b: &str) -> FrontendExpr {
        if_else(
            p2(P::Eq, var(b), int(32)),
            bool_lit(true),
            if_else(
                p2(P::Ge, var(b), int(9)),
                p2(P::Le, var(b), int(13)),
                bool_lit(false),
            ),
        )
    }

    fn split_trim_ascii(&mut self) -> String {
        self.runtime("split_trim_ascii", |ctx, name| {
            let lloop = format!("{name}__l");
            let rloop = format!("{name}__r");
            let lbody = if_else(
                p2(P::Ge, var("i"), var("n")),
                var("i"),
                let_in(
                    "b",
                    p2(P::StrByteAt, var("s"), var("i")),
                    if_else(
                        Self::is_ascii_ws("b"),
                        app(
                            &lloop,
                            vec![var("s"), p2(P::Add, var("i"), int(1)), var("n")],
                        ),
                        var("i"),
                    ),
                ),
            );
            ctx.define(&lloop, &["s", "i", "n"], lbody);
            let rbody = if_else(
                p2(P::Le, var("j"), var("lo")),
                var("j"),
                let_in(
                    "b",
                    p2(P::StrByteAt, var("s"), p2(P::Sub, var("j"), int(1))),
                    if_else(
                        Self::is_ascii_ws("b"),
                        app(
                            &rloop,
                            vec![var("s"), var("lo"), p2(P::Sub, var("j"), int(1))],
                        ),
                        var("j"),
                    ),
                ),
            );
            ctx.define(&rloop, &["s", "lo", "j"], rbody);
            let body = let_in(
                "n",
                p1(P::StrLen, var("s")),
                let_in(
                    "lo",
                    app(&lloop, vec![var("s"), int(0), var("n")]),
                    let_in(
                        "hi",
                        app(&rloop, vec![var("s"), var("lo"), var("n")]),
                        mimoid_lang_common::ir::prim(
                            P::StrSlice,
                            vec![var("s"), var("lo"), p2(P::Sub, var("hi"), var("lo"))],
                        ),
                    ),
                ),
            );
            ctx.define(name, &["s"], body);
        })
    }

    fn string_split_helpers(&mut self) -> (String, String) {
        let trim_name = self.split_trim_ascii();
        let push_name = self.runtime("split_push", |ctx, name| {
            let trimmed = if_else(
                p2(P::Ne, p2(P::BitAnd, var("opts"), int(2)), int(0)),
                app(&trim_name, vec![var("raw")]),
                var("raw"),
            );
            let skip = if_else(
                p2(P::Ne, p2(P::BitAnd, var("opts"), int(1)), int(0)),
                p2(P::Eq, p1(P::StrLen, var("part")), int(0)),
                bool_lit(false),
            );
            let body = let_in(
                "raw",
                mimoid_lang_common::ir::prim(
                    P::StrSlice,
                    vec![var("s"), var("start"), p2(P::Sub, var("end"), var("start"))],
                ),
                let_in(
                    "part",
                    trimmed,
                    if_else(
                        skip,
                        var("acc"),
                        make_con(TAG_CONS, "_Cons", vec![var("part"), var("acc")]),
                    ),
                ),
            );
            ctx.define(name, &["acc", "s", "start", "end", "opts"], body);
        });
        let list_to_arr = |acc: FrontendExpr| {
            app(
                qualified_symbol(&ModulePath::from_dotted("__CoreList"), "toArray"),
                vec![app(
                    qualified_symbol(&ModulePath::from_dotted("__CoreList"), "rev"),
                    vec![acc],
                )],
            )
        };
        let char_split = self.runtime("string_split_chars", |ctx, name| {
            let match_name = format!("{name}__match");
            let mbody = if_else(
                p2(P::Ge, var("k"), var("m")),
                bool_lit(false),
                if_else(
                    p2(P::Eq, var("b"), p2(P::ArrayGet, var("seps"), var("k"))),
                    bool_lit(true),
                    app(
                        &match_name,
                        vec![
                            var("b"),
                            var("seps"),
                            p2(P::Add, var("k"), int(1)),
                            var("m"),
                        ],
                    ),
                ),
            );
            ctx.define(&match_name, &["b", "seps", "k", "m"], mbody);
            let loop_name = format!("{name}__loop");
            let is_sep = if_else(
                p2(P::Eq, var("m"), int(0)),
                Self::is_ascii_ws("b"),
                app(&match_name, vec![var("b"), var("seps"), int(0), var("m")]),
            );
            let step = let_in(
                "b",
                p2(P::StrByteAt, var("s"), var("i")),
                if_else(
                    is_sep,
                    app(
                        &loop_name,
                        vec![
                            var("s"),
                            var("n"),
                            var("seps"),
                            var("m"),
                            var("opts"),
                            p2(P::Add, var("i"), int(1)),
                            p2(P::Add, var("i"), int(1)),
                            app(
                                &push_name,
                                vec![var("acc"), var("s"), var("start"), var("i"), var("opts")],
                            ),
                        ],
                    ),
                    app(
                        &loop_name,
                        vec![
                            var("s"),
                            var("n"),
                            var("seps"),
                            var("m"),
                            var("opts"),
                            p2(P::Add, var("i"), int(1)),
                            var("start"),
                            var("acc"),
                        ],
                    ),
                ),
            );
            let lbody = if_else(
                p2(P::Ge, var("i"), var("n")),
                list_to_arr(app(
                    &push_name,
                    vec![var("acc"), var("s"), var("start"), var("i"), var("opts")],
                )),
                step,
            );
            ctx.define(
                &loop_name,
                &["s", "n", "seps", "m", "opts", "i", "start", "acc"],
                lbody,
            );
            let null_err = exceptions::raise(
                exceptions::NULL_REFERENCE,
                str_lit("Object reference not set to an instance of an object."),
            );
            let m_expr = if_else(
                Self::is_null_str("seps"),
                int(0),
                p1(P::ArrayLen, var("seps")),
            );
            let body = if_else(
                Self::is_null_str("s"),
                null_err,
                let_in(
                    "n",
                    p1(P::StrLen, var("s")),
                    let_in(
                        "m",
                        m_expr,
                        app(
                            &loop_name,
                            vec![
                                var("s"),
                                var("n"),
                                var("seps"),
                                var("m"),
                                var("opts"),
                                int(0),
                                int(0),
                                make_con(TAG_NIL, "Nil", Vec::new()),
                            ],
                        ),
                    ),
                ),
            );
            ctx.define(name, &["s", "seps", "opts"], body);
        });
        let str_split = self.runtime("string_split_strings", |ctx, name| {
            let match_name = format!("{name}__match");
            let matches_sep = let_in(
                "sep",
                p2(P::ArrayGet, var("seps"), var("k")),
                if_else(
                    Self::is_null_str("sep"),
                    app(
                        &match_name,
                        vec![
                            var("s"),
                            var("n"),
                            var("i"),
                            var("seps"),
                            p2(P::Add, var("k"), int(1)),
                            var("m"),
                        ],
                    ),
                    let_in(
                        "slen",
                        p1(P::StrLen, var("sep")),
                        let_in(
                            "fits",
                            if_else(
                                p2(P::Gt, var("slen"), int(0)),
                                p2(P::Le, p2(P::Add, var("i"), var("slen")), var("n")),
                                bool_lit(false),
                            ),
                            if_else(
                                fits_cond(),
                                if_else(
                                    p2(
                                        P::StrEq,
                                        mimoid_lang_common::ir::prim(
                                            P::StrSlice,
                                            vec![var("s"), var("i"), var("slen")],
                                        ),
                                        var("sep"),
                                    ),
                                    var("slen"),
                                    app(
                                        &match_name,
                                        vec![
                                            var("s"),
                                            var("n"),
                                            var("i"),
                                            var("seps"),
                                            p2(P::Add, var("k"), int(1)),
                                            var("m"),
                                        ],
                                    ),
                                ),
                                app(
                                    &match_name,
                                    vec![
                                        var("s"),
                                        var("n"),
                                        var("i"),
                                        var("seps"),
                                        p2(P::Add, var("k"), int(1)),
                                        var("m"),
                                    ],
                                ),
                            ),
                        ),
                    ),
                ),
            );
            fn fits_cond() -> FrontendExpr {
                var("fits")
            }
            let mbody = if_else(p2(P::Ge, var("k"), var("m")), int(0), matches_sep);
            ctx.define(&match_name, &["s", "n", "i", "seps", "k", "m"], mbody);
            let loop_name = format!("{name}__loop");
            let step = let_in(
                "mlen",
                app(
                    &match_name,
                    vec![var("s"), var("n"), var("i"), var("seps"), int(0), var("m")],
                ),
                if_else(
                    p2(P::Gt, var("mlen"), int(0)),
                    let_in(
                        "next",
                        p2(P::Add, var("i"), var("mlen")),
                        app(
                            &loop_name,
                            vec![
                                var("s"),
                                var("n"),
                                var("seps"),
                                var("m"),
                                var("opts"),
                                var("next"),
                                var("next"),
                                app(
                                    &push_name,
                                    vec![var("acc"), var("s"), var("start"), var("i"), var("opts")],
                                ),
                            ],
                        ),
                    ),
                    app(
                        &loop_name,
                        vec![
                            var("s"),
                            var("n"),
                            var("seps"),
                            var("m"),
                            var("opts"),
                            p2(P::Add, var("i"), int(1)),
                            var("start"),
                            var("acc"),
                        ],
                    ),
                ),
            );
            let lbody = if_else(
                p2(P::Ge, var("i"), var("n")),
                list_to_arr(app(
                    &push_name,
                    vec![var("acc"), var("s"), var("start"), var("i"), var("opts")],
                )),
                step,
            );
            ctx.define(
                &loop_name,
                &["s", "n", "seps", "m", "opts", "i", "start", "acc"],
                lbody,
            );
            let null_err = exceptions::raise(
                exceptions::NULL_REFERENCE,
                str_lit("Object reference not set to an instance of an object."),
            );
            let m_expr = if_else(
                Self::is_null_str("seps"),
                int(0),
                p1(P::ArrayLen, var("seps")),
            );
            let body = if_else(
                Self::is_null_str("s"),
                null_err,
                let_in(
                    "m",
                    m_expr,
                    if_else(
                        p2(P::Eq, var("m"), int(0)),
                        app(&char_split, vec![var("s"), int(0), var("opts")]),
                        let_in(
                            "n",
                            p1(P::StrLen, var("s")),
                            app(
                                &loop_name,
                                vec![
                                    var("s"),
                                    var("n"),
                                    var("seps"),
                                    var("m"),
                                    var("opts"),
                                    int(0),
                                    int(0),
                                    make_con(TAG_NIL, "Nil", Vec::new()),
                                ],
                            ),
                        ),
                    ),
                ),
            );
            ctx.define(name, &["s", "seps", "opts"], body);
        });
        (char_split, str_split)
    }

    fn single_elem_array(&mut self, elem: FrontendExpr) -> FrontendExpr {
        let av = self.fresh.fresh("_sparr");
        let sv = self.fresh.fresh("_spset");
        let made = p2(P::ArrayNew, int(1), int(0));
        let set_e = mimoid_lang_common::ir::prim(P::ArraySet, vec![var(&av), int(0), elem]);
        let_in(av.clone(), made, let_in(sv, set_e, var(&av)))
    }

    fn split_call_for_sep(
        &mut self,
        recv: FrontendExpr,
        sep: FrontendExpr,
        sep_ty: Option<&Ty>,
        opts: FrontendExpr,
    ) -> FrontendExpr {
        let (char_split, str_split) = self.string_split_helpers();
        match sep_ty {
            Some(t) if *t == Ty::con(CHAR) => {
                let arr = self.single_elem_array(sep);
                app(char_split, vec![recv, arr, opts])
            }
            Some(t) if *t == Ty::con(STRING) => {
                let arr = self.single_elem_array(sep);
                app(str_split, vec![recv, arr, opts])
            }
            Some(t) if argument_of(t, ARRAY) == Some(&Ty::con(STRING)) => {
                app(str_split, vec![recv, sep, opts])
            }
            Some(t) if argument_of(t, ARRAY) == Some(&Ty::con(CHAR)) => {
                app(char_split, vec![recv, sep, opts])
            }
            _ => app(char_split, vec![recv, sep, opts]),
        }
    }

    /// `s.Split(...)`.
    pub(super) fn string_split_instance(&mut self, recv: TypedExpr, arg: TypedExpr) -> TypedExpr {
        let (char_split, _) = self.string_split_helpers();
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let part_tys: Vec<Ty> = parts.into_iter().cloned().collect();
        let rv = self.fresh.fresh("_spthis");
        let body = match (&arg.expr, part_tys.len()) {
            (
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2,
                    fields,
                    ..
                },
                _,
            ) if fields.len() == 2 => self.split_call_for_sep(
                var(&rv),
                fields[0].clone(),
                part_tys.first(),
                fields[1].clone(),
            ),
            (_, 2) => {
                let [seps, opts] = ["_spseps", "_spopts"].map(|n| self.fresh.fresh(n));
                let call =
                    self.split_call_for_sep(var(&rv), var(&seps), part_tys.first(), var(&opts));
                case_expr(
                    arg.expr,
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![seps, opts],
                        body: call,
                    }],
                    None,
                )
            }
            (FrontendExpr::MakeCon { tag: 0, fields, .. }, _) if fields.is_empty() => {
                app(char_split, vec![var(&rv), int(0), int(0)])
            }
            _ if arg.ty.as_ref() == Some(&Ty::con(UNIT)) => {
                app(char_split, vec![var(&rv), int(0), int(0)])
            }
            _ => {
                let sep_ty = if arg.is_string {
                    Some(Ty::con(STRING))
                } else {
                    arg.ty
                };
                self.split_call_for_sep(var(&rv), arg.expr, sep_ty.as_ref(), int(0))
            }
        };
        let arr_ty = Ty::apps(Ty::con(ARRAY), vec![Ty::con(STRING)]);
        TypedExpr::array(let_in(rv, recv.expr, body)).of_type(&arr_ty)
    }

    /// `s.StartsWith(prefix)` or `s.EndsWith(suffix)`.
    pub(super) fn string_starts_or_ends(
        &mut self,
        recv: TypedExpr,
        arg: TypedExpr,
        is_end: bool,
    ) -> TypedExpr {
        let eq = self.string_equals_ordinal();
        let [sv, pv, sl, pl] = ["_sws", "_swp", "_swsl", "_swpl"].map(|n| self.fresh.fresh(n));
        let offset = if is_end {
            p2(P::Sub, var(&sl), var(&pl))
        } else {
            int(0)
        };
        let slice = mimoid_lang_common::ir::prim(P::StrSlice, vec![var(&sv), offset, var(&pl)]);
        let body = let_in(
            &sv,
            recv.expr,
            let_in(
                &pv,
                arg.expr,
                let_in(
                    &sl,
                    p1(P::StrLen, var(&sv)),
                    let_in(
                        &pl,
                        p1(P::StrLen, var(&pv)),
                        if_else(
                            p2(P::Lt, var(&sl), var(&pl)),
                            bool_lit(false),
                            app(eq, vec![slice, var(&pv)]),
                        ),
                    ),
                ),
            ),
        );
        TypedExpr::scalar(body).of_type(&Ty::con(BOOL))
    }
}

fn is_option(ty: &Ty) -> bool {
    matches!(ty.head_con(), Some(OPTION | VALUE_OPTION))
}
