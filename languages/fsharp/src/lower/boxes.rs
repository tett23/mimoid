//! The values of the type `obj` (ADR 0317, 6): a value whose header does not tell its type becomes
//! an `_Object` with the name that .NET gives the type. A test of a value that is no `_Object`, or
//! whose type was not known, stops the program.

use super::exceptions::{INVALID_CAST, NULL_REFERENCE, raise};
use super::{
    Binding, LowerCtx, TAG_CULTURE_INFO, TAG_DECLARED, TAG_EXCEPTION, TAG_NONE, TAG_OBJECT,
    TAG_TUPLE2, TAG_VALUE_NONE, TypeMemberInfo, TypedExpr, atomic_base_ident, case_expr,
    contains_ident, error_at, unsupported_type_test,
};
use crate::typeck::{
    ARRAY, BIGINT, BOOL, CHAR, CULTURE_INFO, EXN, FLOAT, FLOAT32, HASH_SET, INT, LAZY, LIST, OBJ,
    OPTION, REF, RESULT, SEQ, STRING, TESTED, UNIT, VALUE_OPTION, argument_of, is_integer,
    tuple_items,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::exact;
use mimoid_lang_common::infer::{RuntimeKind, is_determined, place_of};
use mimoid_lang_common::ir::{
    app, bool_lit, if_else, int, let_in, make_con, p1, p2, rt_putstr, str_lit, unit,
    unsupported as stop, var,
};
use mimoid_lang_common::names::ModulePath;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const OBJECT: &str = "_Object";
/// The kind, the name of the type, the name that messages show, and the value.
pub(super) const FIELDS: [&str; 4] = ["_kind", "_type", "_shown", "_value"];

// The kinds of an `_Object`.
const NULL: i64 = 0;
/// The value has the type with the name in the object.
const NAMED: i64 = 1;
/// An instance of a class or an exception, whose header tells its type.
const INSTANCE: i64 = 2;
/// The compiler did not find the type.
const UNKNOWN: i64 = 3;

/// A value of the type `seq<T>` with this name, which is a list, a set, an array or a string of `T`
/// or another sequence.
const SEQUENCE: i64 = 4;

/// The types of which .NET takes the arrays for one another.
const SAME_ARRAYS: [&[&str]; 5] = [
    &["System.Int32", "System.UInt32"],
    &["System.Int64", "System.UInt64"],
    &["System.Int16", "System.UInt16"],
    &["System.Byte", "System.SByte"],
    &["System.IntPtr", "System.UIntPtr"],
];
const INT32: &str = "System.Int32";

/// Whether the file may have values of the type `obj`.
pub(super) fn may_make_objects(cst: &CstNode) -> bool {
    let names = [OBJ, "box", "Object"];
    let tokens = cst.collect_tokens();
    tokens
        .iter()
        .any(|(_, t)| names.iter().any(|w| contains_ident(t, w)))
}

/// The module without names in the environment of a program with `may_make_objects`. No name of a
/// program has a space.
pub(super) fn object_mark() -> ModulePath {
    ModulePath(vec!["values of the type obj".to_owned()])
}

/// `null` of the type `obj`. Its value is `None`, which is `null` in .NET.
fn null() -> FrontendExpr {
    let none = make_con(TAG_NONE, "None", Vec::new());
    make_object(NULL, str_lit(""), str_lit(""), none)
}

fn is_null_literal(e: &FrontendExpr) -> bool {
    matches!(e, FrontendExpr::MakeCon { ctor_name, fields, .. }
        if ctor_name == OBJECT && matches!(fields[0], FrontendExpr::IntLit(NULL)))
}

fn make_object(
    kind: i64,
    name: FrontendExpr,
    shown: FrontendExpr,
    value: FrontendExpr,
) -> FrontendExpr {
    make_con(TAG_OBJECT, OBJECT, vec![int(kind), name, shown, value])
}

pub(super) fn is_object(ty: &Ty) -> bool {
    *ty == Ty::con(OBJ)
}

fn object_alt(body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag: TAG_OBJECT,
        ctor_name: OBJECT.to_owned(),
        bindings: FIELDS.iter().map(|&f| f.to_owned()).collect(),
        body,
    }
}

fn is_kind(kind: i64) -> FrontendExpr {
    p2(P::Eq, var("_kind"), int(kind))
}

fn is_small(x: &str) -> FrontendExpr {
    p1(P::ExactIsSmall, var(x))
}

fn one_of(name: &str, names: &[String]) -> FrontendExpr {
    names.iter().rev().fold(bool_lit(false), |rest, n| {
        let is_it = p2(P::StrEq, var(name), str_lit(n));
        match rest {
            FrontendExpr::BoolLit(false) => is_it,
            rest => if_else(is_it, bool_lit(true), rest),
        }
    })
}

/// The name of a type in a message, without the modules around it.
fn shown_name(name: &str) -> String {
    let (head, args) = name.split_at(name.find('[').unwrap_or(name.len()));
    let head = head.rsplit('+').next().unwrap_or(head);
    format!("{head}{args}")
}

/// What a value of a type is as an `obj`.
struct Held {
    kind: i64,
    name: String,
    /// Empty when the name that .NET shows is that of a type inside this one.
    shown: String,
}

/// What `:?>` gives for `null`.
enum OfNull {
    Value(FrontendExpr),
    /// `NullReferenceException`
    Raises,
    /// .NET gives `null`, which the values here do not have.
    Unsupported,
}

/// The type that a test or a cast asks for.
enum Target {
    /// Every value but `null`
    Object,
    /// The function tells it by the header of the value.
    Instance(String),
    /// The names of the types that pass the test, and those that pass the cast. `true` when a
    /// sequence may be of one of these types.
    Named(Vec<String>, Vec<String>, bool),
    /// The name of a type `seq<T>`, and the names of the other types that pass.
    Sequence(String, Vec<String>),
}

impl LowerCtx {
    fn may_have_objects(&self) -> bool {
        !self.is_stdlib_unit && self.env.has_module(&object_mark())
    }

    /// The name that .NET gives `ty`, if the compiler knows it. The names of the types of
    /// exceptions are not in the types that the inference gives.
    fn dotnet_name(&self, ty: &Ty) -> Option<String> {
        if let Ty::Pi { dom, cod, .. } = ty {
            let (dom, cod) = (self.dotnet_name(dom)?, self.dotnet_name(cod)?);
            return Some(format!("Microsoft.FSharp.Core.FSharpFunc`2[{dom},{cod}]"));
        }
        if let Some(item) = argument_of(ty, ARRAY) {
            return Some(format!("{}[]", self.dotnet_name(item)?));
        }
        if let Some(items) = tuple_items(ty) {
            return self.tuple_name(&items);
        }
        let (head, args) = ty.spine();
        let Ty::Con(con) = head else {
            return None;
        };
        let name = match con.as_str() {
            INT => INT32,
            "int64" => "System.Int64",
            "int16" => "System.Int16",
            "sbyte" => "System.SByte",
            "byte" => "System.Byte",
            "uint16" => "System.UInt16",
            "uint32" => "System.UInt32",
            "uint64" => "System.UInt64",
            "nativeint" => "System.IntPtr",
            "unativeint" => "System.UIntPtr",
            FLOAT => "System.Double",
            FLOAT32 => "System.Single",
            STRING => "System.String",
            CHAR => "System.Char",
            BOOL => "System.Boolean",
            OBJ => "System.Object",
            BIGINT => "System.Numerics.BigInteger",
            UNIT => "Microsoft.FSharp.Core.Unit",
            LIST => "Microsoft.FSharp.Collections.FSharpList`1",
            "Set" => "Microsoft.FSharp.Collections.FSharpSet`1",
            "Map" => "Microsoft.FSharp.Collections.FSharpMap`2",
            OPTION => "Microsoft.FSharp.Core.FSharpOption`1",
            VALUE_OPTION => "Microsoft.FSharp.Core.FSharpValueOption`1",
            RESULT => "Microsoft.FSharp.Core.FSharpResult`2",
            REF => "Microsoft.FSharp.Core.FSharpRef`1",
            LAZY => "System.Lazy`1",
            HASH_SET => "System.Collections.Generic.HashSet`1",
            CULTURE_INFO => "System.Globalization.CultureInfo",
            SEQ => "System.Collections.Generic.IEnumerable`1",
            _ => {
                let ty = self.env.inference.runtime_types.get(con)?;
                return self.with_arguments(&ty.name, &args);
            }
        };
        self.with_arguments(name, &args)
    }

    fn with_arguments(&self, name: &str, args: &[&Ty]) -> Option<String> {
        if args.is_empty() {
            return Some(name.to_owned());
        }
        let args: Option<Vec<String>> = args.iter().map(|t| self.dotnet_name(t)).collect();
        Some(format!("{name}[{}]", args?.join(",")))
    }

    /// A tuple with more than seven items has the others in a tuple of their own.
    fn tuple_name(&self, items: &[&Ty]) -> Option<String> {
        let (first, rest) = items.split_at(items.len().min(7));
        let names: Option<Vec<String>> = first.iter().map(|t| self.dotnet_name(t)).collect();
        let mut names = names?;
        if !rest.is_empty() {
            names.push(self.tuple_name(rest)?);
        }
        Some(format!("System.Tuple`{}[{}]", names.len(), names.join(",")))
    }

    fn runtime_kind(&self, ty: &Ty) -> Option<&RuntimeKind> {
        let types = &self.env.inference.runtime_types;
        ty.head_con().and_then(|c| types.get(c)).map(|t| &t.kind)
    }

    /// The class of the inputs that `ty` is, and whether its arguments are known at run time: the
    /// header of an instance does not tell them.
    fn class_type(&self, ty: &Ty) -> Option<TypeMemberInfo> {
        self.lookup_type_info(ty.head_con()?)
            .filter(TypeMemberInfo::is_class)
    }

    /// How a value of `ty` is held as an `obj`.
    fn held(&self, ty: &Ty) -> Held {
        let of_kind = |kind| Held {
            kind,
            name: String::new(),
            shown: String::new(),
        };
        if *ty == Ty::con(EXN) {
            return of_kind(INSTANCE);
        }
        let is_generic = !ty.spine().1.is_empty();
        match (self.class_type(ty), self.runtime_kind(ty)) {
            (Some(_), _) if !is_generic => return of_kind(INSTANCE),
            (Some(info), _) if self.is_inherited(&info) => return of_kind(UNKNOWN),
            // An interface, which does not tell the class of the value
            (None, Some(RuntimeKind::Class { .. })) => return of_kind(UNKNOWN),
            _ => {}
        }
        let Some(name) = self.dotnet_name(ty) else {
            return of_kind(UNKNOWN);
        };
        if argument_of(ty, SEQ).is_some() {
            return Held {
                name,
                ..of_kind(SEQUENCE)
            };
        }
        let is_inner = matches!(ty, Ty::Pi { .. })
            || matches!(
                self.runtime_kind(ty),
                Some(RuntimeKind::Union { is_shown: false })
            );
        let shown = if is_inner {
            String::new()
        } else {
            shown_name(&name)
        };
        Held {
            kind: NAMED,
            name,
            shown,
        }
    }

    /// `e` as an `obj` when it is a value of the type `ty`.
    pub(super) fn as_object(&mut self, ty: &Ty, e: FrontendExpr) -> TypedExpr {
        if is_object(ty) {
            return TypedExpr::scalar(e).of_type(ty);
        }
        let expr = if *ty == Ty::con(UNIT) {
            let_in(self.fresh.fresh("_unit"), e, null())
        } else {
            let Held { kind, name, shown } = self.held(ty);
            let make = self.object_function();
            let is_null = bool_lit(kind != UNKNOWN && !self.is_immediate(ty));
            let args = vec![int(kind), str_lit(name), str_lit(shown), is_null, e];
            app(make, args)
        };
        TypedExpr::scalar(expr).of_type(&Ty::con(OBJ))
    }

    /// Whether the values of `ty` may be immediate without being `null`.
    fn is_immediate(&self, ty: &Ty) -> bool {
        let is_number = [FLOAT, FLOAT32, BIGINT, CHAR, BOOL].map(Ty::con);
        is_integer(ty) || is_number.contains(ty) || self.is_enumeration(ty)
    }

    /// The function that makes an `_Object`. `_null` tells that an immediate value is `null`.
    fn object_function(&mut self) -> String {
        self.runtime("object", |ctx, name| {
            let whole = object_alt(var("x"));
            let none = FrontendAlt {
                tag: TAG_NONE,
                ctor_name: "None".to_owned(),
                bindings: Vec::new(),
                body: null(),
            };
            let made = make_con(
                TAG_OBJECT,
                OBJECT,
                FIELDS[..3]
                    .iter()
                    .map(|&f| var(f))
                    .chain([var("x")])
                    .collect(),
            );
            let small = if_else(var("_null"), null(), made.clone());
            let other = case_expr(var("x"), vec![whole, none], Some(made));
            let body = if_else(is_small("x"), small, other);
            ctx.define(name, &["_kind", "_type", "_shown", "_null", "x"], body);
        })
    }

    /// The function that gives an `_Object` back, and stops at another value.
    fn checked_object(&mut self) -> String {
        self.runtime("checked_object", |ctx, name| {
            let why = ctx.stop_unknown();
            let whole = object_alt(var("x"));
            let body = if_else(
                is_small("x"),
                why.clone(),
                case_expr(var("x"), vec![whole], Some(why)),
            );
            ctx.define(name, &["_place", "x"], body);
        })
    }

    /// Stop at the variable `_place`.
    fn stop_unknown(&mut self) -> FrontendExpr {
        let why = stop(&mut self.fresh, "cannot determine the type of this value");
        let_in(self.fresh.fresh("_written"), rt_putstr(var("_place")), why)
    }

    /// `body` with the fields of the object `x`.
    fn open(&mut self, x: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
        let check = self.checked_object();
        let x = app(check, vec![var("_place"), x]);
        case_expr(x, vec![object_alt(body)], None)
    }

    fn enumerations(&self) -> Vec<String> {
        let types = self.env.inference.runtime_types.values();
        types
            .filter(|t| matches!(t.kind, RuntimeKind::Enum { is_int: true }))
            .map(|t| t.name.clone())
            .collect()
    }

    /// The names of the types whose arrays pass a test for an array of `item`. `None` when a value
    /// of another type may be an `item`.
    fn array_names(&self, item: &Ty) -> Option<Vec<String>> {
        let name = self.dotnet_name(item)?;
        let is_open = is_object(item)
            || argument_of(item, ARRAY).is_some()
            || argument_of(item, SEQ).is_some()
            || matches!(self.runtime_kind(item), Some(RuntimeKind::Class { .. }));
        if is_open {
            return None;
        }
        let mut same: Vec<String> = SAME_ARRAYS
            .iter()
            .find(|names| names.contains(&name.as_str()))
            .map(|names| names.iter().map(|&n| n.to_owned()).collect())
            .unwrap_or_default();
        let enumerations = self.enumerations();
        if same.iter().any(|n| n == INT32) || enumerations.contains(&name) {
            same = vec![INT32.to_owned(), "System.UInt32".to_owned()];
            same.extend(enumerations);
        } else if matches!(self.runtime_kind(item), Some(RuntimeKind::Enum { .. })) {
            return None;
        }
        if same.is_empty() {
            same.push(name);
        }
        Some(same.into_iter().map(|n| format!("{n}[]")).collect())
    }

    /// What a test for `ty` asks, where the source writes the type at `node`.
    fn target(&mut self, ty: &Ty, node: Option<&CstNode>) -> Option<Target> {
        if is_object(ty) {
            return Some(Target::Object);
        }
        if *ty == Ty::con(EXN) {
            let text = node?.collect_text();
            let path: Vec<String> = text.split('.').map(|p| p.trim().to_owned()).collect();
            let name = self.exception_named(&path)?;
            return Some(Target::Instance(self.instance_test(name)));
        }
        if let Some(info) = self.class_type(ty) {
            if ty.spine().1.is_empty() {
                return self.class_test(&info).map(Target::Instance);
            }
            if self.is_inherited(&info) {
                return None;
            }
        } else if matches!(self.runtime_kind(ty), Some(RuntimeKind::Class { .. })) {
            return None;
        }
        if let Some(item) = argument_of(ty, ARRAY) {
            let names = self.array_names(item)?;
            return Some(Target::Named(names.clone(), names, true));
        }
        if let Some(item) = argument_of(ty, SEQ) {
            let mut names = self.array_names(item)?;
            for collection in [LIST, "Set"] {
                let of_item = Ty::app(Ty::con(collection), item.clone());
                names.push(self.dotnet_name(&of_item)?);
            }
            if *item == Ty::con(CHAR) {
                names.push(self.dotnet_name(&Ty::con(STRING))?);
            }
            return Some(Target::Sequence(self.dotnet_name(ty)?, names));
        }
        let name = self.dotnet_name(ty)?;
        let enumerations = self.enumerations();
        // A cast takes the values of the integer type that holds an enumeration.
        let casts = match self.runtime_kind(ty) {
            Some(RuntimeKind::Enum { is_int: false }) => return None,
            _ if name == INT32 || enumerations.contains(&name) => {
                let mut names = vec![INT32.to_owned()];
                names.extend(enumerations);
                names
            }
            _ => vec![name.clone()],
        };
        let is_collection = [STRING, LIST, "Set"].contains(&ty.head_con().unwrap_or_default());
        Some(Target::Named(vec![name], casts, is_collection))
    }

    /// The function that tells whether a value is an exception of the type `name`.
    fn instance_test(&mut self, name: &'static str) -> String {
        let of_type = self.exception_test(name);
        self.runtime(
            &format!("is_exception_{}", name.replace('.', "_")),
            |ctx, f| {
                let is_it = of_type.map_or(bool_lit(true), |t| app(t, vec![var("x")]));
                let alt = |tag, ctor_name: &str, fields: usize| FrontendAlt {
                    tag,
                    ctor_name: ctor_name.to_owned(),
                    bindings: (0..fields).map(|i| format!("_u{i}")).collect(),
                    body: is_it.clone(),
                };
                let alts = vec![
                    alt(TAG_EXCEPTION, "_Exception", 2),
                    alt(TAG_DECLARED, "_Declared", 3),
                ];
                let other = case_expr(var("x"), alts, Some(bool_lit(false)));
                let body = if_else(is_small("x"), bool_lit(false), other);
                ctx.define(f, &["x"], body);
            },
        )
    }

    /// Whether the fields of an object that is not `null` pass.
    fn passes(&mut self, target: &Target, is_cast: bool) -> FrontendExpr {
        match target {
            Target::Object => if_else(self.is_null(), bool_lit(false), bool_lit(true)),
            Target::Instance(test) => app(test, vec![var("_value")]),
            Target::Named(tests, casts, is_collection) => {
                let names = if is_cast { casts } else { tests };
                let is_it = if_else(is_kind(NAMED), one_of("_type", names), bool_lit(false));
                let is_it = if *is_collection {
                    if_else(is_kind(SEQUENCE), self.stop_unknown(), is_it)
                } else {
                    is_it
                };
                if_else(is_kind(UNKNOWN), self.stop_unknown(), is_it)
            }
            Target::Sequence(name, names) => {
                // Two different types `seq<T>` may have a value in common, like an array.
                let same = one_of("_type", std::slice::from_ref(name));
                let same = if_else(same, bool_lit(true), self.stop_unknown());
                let is_it = if_else(is_kind(NAMED), one_of("_type", names), bool_lit(false));
                let is_it = if_else(is_kind(SEQUENCE), same, is_it);
                if_else(is_kind(UNKNOWN), self.stop_unknown(), is_it)
            }
        }
    }

    fn place_literal(&self, node: &CstNode) -> FrontendExpr {
        str_lit(self.place_text(node))
    }

    /// The type that a test at `target` asks for.
    fn tested(&self, target: &CstNode) -> Option<Ty> {
        let ty = self.type_at(target)?;
        Some(argument_of(&ty, TESTED).cloned().unwrap_or(ty))
    }

    /// The function that tells whether an `obj` passes the test `:? target`.
    fn object_test(&mut self, target: &CstNode) -> Result<String, String> {
        let ty = self.tested(target);
        let found = ty.and_then(|ty| Some((self.target(&ty, Some(target))?, ty)));
        let Some((wanted, ty)) = found else {
            return Err(unsupported_type_test(target));
        };
        // `null` is `None` and `()`.
        let null = [OPTION, UNIT].contains(&ty.head_con().unwrap_or_default());
        let body = self.passes(&wanted, false);
        let body = if_else(is_kind(NULL), bool_lit(null), body);
        let body = self.open(var("x"), body);
        let body = let_in("_place", self.place_literal(target), body);
        let name = self.gen_sym("_rt_test");
        let name = self.fresh.fresh(&name);
        self.define(&name, &["x"], body);
        Ok(name)
    }

    /// `x :? target` for an `obj`.
    pub(super) fn test_object(
        &mut self,
        x: FrontendExpr,
        target: &CstNode,
    ) -> Result<TypedExpr, String> {
        let test = self.object_test(target)?;
        Ok(TypedExpr::scalar(app(test, vec![x])))
    }

    /// The pattern `:? target as inner` for an `obj`.
    pub(super) fn object_pattern(&mut self, target: &CstNode, inner: Pat) -> Result<Pat, String> {
        let test = self.object_test(target)?;
        let ty = self.tested(target);
        if ty.as_ref().is_some_and(is_object) {
            return Ok(Pat::Test(test, Box::new(inner)));
        }
        let is_unit = ty == Some(Ty::con(UNIT));
        let inner = match inner {
            Pat::Wild => Pat::Wild,
            // The value of `()` is `null` in the object.
            _ if is_unit => return Err(unsupported_type_test(target)),
            inner => Pat::Con {
                ctor: OBJECT.to_owned(),
                tag: TAG_OBJECT,
                args: vec![Pat::Wild, Pat::Wild, Pat::Wild, inner],
            },
        };
        Ok(Pat::Test(test, Box::new(inner)))
    }

    /// The value `null` at `node`.
    pub(super) fn null_value(&self, node: &CstNode) -> TypedExpr {
        match self.type_at(node).filter(is_object) {
            Some(ty) => TypedExpr::scalar(null()).of_type(&ty),
            None => TypedExpr::scalar(int(0)), // default: `null`
        }
    }

    /// `Unchecked.defaultof<'T>` for the inferred type `ty`.
    pub(super) fn default_value(&self, ty: Option<&Ty>) -> TypedExpr {
        let Some(ty) = ty else {
            return TypedExpr::scalar(int(0)); // default: zero or `null` for an unknown type
        };
        if is_object(ty) {
            return TypedExpr::scalar(null()).of_type(ty);
        }
        if *ty == Ty::con(FLOAT) || *ty == Ty::con(FLOAT32) {
            return TypedExpr::float(FrontendExpr::FloatLit(0.0)).of_type(ty);
        }
        if *ty == Ty::con(BIGINT) {
            return TypedExpr::scalar(exact::lit(0)).of_type(ty);
        }
        if *ty == Ty::con(BOOL) {
            return TypedExpr::scalar(bool_lit(false)).of_type(ty);
        }
        if *ty == Ty::con(UNIT) {
            return TypedExpr::scalar(unit()).of_type(ty);
        }
        if *ty == Ty::con(STRING) {
            return TypedExpr::string(int(0)).of_type(ty); // default: `null`
        }
        if argument_of(ty, OPTION).is_some() {
            return TypedExpr::scalar(make_con(TAG_NONE, "None", Vec::new())).of_type(ty);
        }
        if argument_of(ty, VALUE_OPTION).is_some() {
            return TypedExpr::scalar(make_con(TAG_VALUE_NONE, "ValueNone", Vec::new()))
                .of_type(ty);
        }
        TypedExpr::scalar(int(0)).of_type(ty) // default: zero or `null`
    }

    /// `isNull x` (`Microsoft.FSharp.Core.Operators.isNull`).
    pub(super) fn test_is_null(&mut self, x: TypedExpr) -> TypedExpr {
        if x.ty.as_ref().is_some_and(is_object) {
            let test = app(self.null_test(true, str_lit("")), vec![x.expr]);
            return TypedExpr::scalar(test).of_type(&Ty::con(BOOL));
        }
        if x.ty
            .as_ref()
            .is_some_and(|t| argument_of(t, OPTION).is_some())
        {
            let none = FrontendAlt {
                tag: TAG_NONE,
                ctor_name: "None".to_owned(),
                bindings: Vec::new(),
                body: bool_lit(true),
            };
            return TypedExpr::scalar(case_expr(x.expr, vec![none], Some(bool_lit(false))))
                .of_type(&Ty::con(BOOL));
        }
        let test = if self.may_have_objects() {
            self.null_test(false, str_lit(""))
        } else {
            self.runtime("is_null", |ctx, name| {
                let body = if_else(is_small("x"), p2(P::Eq, var("x"), int(0)), bool_lit(false));
                ctx.define(name, &["x"], body);
            })
        };
        TypedExpr::scalar(app(test, vec![x.expr])).of_type(&Ty::con(BOOL))
    }

    fn is_value_type(ty: &Ty) -> bool {
        matches!(
            ty.head_con(),
            Some(
                INT | "int64"
                    | "int16"
                    | "sbyte"
                    | "byte"
                    | "uint16"
                    | "uint32"
                    | "uint64"
                    | "nativeint"
                    | "unativeint"
                    | FLOAT
                    | FLOAT32
                    | BOOL
                    | CHAR
                    | BIGINT
                    | UNIT
                    | VALUE_OPTION
            )
        )
    }

    fn is_boxed_value_type(ty_name: &str) -> FrontendExpr {
        const EXACT: [&str; 16] = [
            "System.Boolean",
            "System.Char",
            "System.SByte",
            "System.Byte",
            "System.Int16",
            "System.UInt16",
            "System.Int32",
            "System.UInt32",
            "System.Int64",
            "System.UInt64",
            "System.IntPtr",
            "System.UIntPtr",
            "System.Single",
            "System.Double",
            "System.Numerics.BigInteger",
            "Microsoft.FSharp.Core.Unit",
        ];
        let names: Vec<String> = EXACT.iter().map(|s| (*s).to_owned()).collect();
        let exact_match = one_of(ty_name, &names);
        // `Microsoft.FSharp.Core.FSharpValueOption`1[...]` starts with length 42.
        let vopt_prefix = "Microsoft.FSharp.Core.FSharpValueOption`1[";
        let vopt_len = vopt_prefix.len() as i64;
        let is_vopt = if_else(
            p2(P::Ge, p1(P::StrLen, var(ty_name)), int(vopt_len)),
            p2(
                P::StrEq,
                mimoid_lang_common::ir::prim(
                    P::StrSlice,
                    vec![var(ty_name), int(0), int(vopt_len)],
                ),
                str_lit(vopt_prefix),
            ),
            bool_lit(false),
        );
        if_else(exact_match, bool_lit(true), is_vopt)
    }

    fn ref_eq_runtime(&mut self) -> String {
        self.runtime("object_reference_equals", |ctx, name| {
            // Unpack a value into `(tag, payload)` where tag is:
            //   0 = null, 1 = boxed value type (never ReferenceEquals anything), 2 = reference identity
            let classify = |v: &str, tag_out: &str, pay_out: &str, cont: FrontendExpr| {
                let bind_pair = |tag: i64, pay: FrontendExpr| {
                    make_con(TAG_TUPLE2, "_Tuple2", vec![int(tag), pay])
                };
                let is_val = Self::is_boxed_value_type("_type");
                let from_obj = if_else(
                    is_kind(NULL),
                    bind_pair(0, int(0)),
                    if_else(
                        if_else(is_kind(NAMED), is_val, bool_lit(false)),
                        bind_pair(1, int(0)),
                        bind_pair(2, var("_value")),
                    ),
                );
                let non_small = case_expr(
                    var(v),
                    vec![object_alt(from_obj)],
                    Some(bind_pair(2, var(v))),
                );
                let classified = if_else(
                    is_small(v),
                    if_else(
                        p2(P::Eq, var(v), int(0)),
                        bind_pair(0, int(0)),
                        bind_pair(2, var(v)),
                    ),
                    non_small,
                );
                case_expr(
                    classified,
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![tag_out.to_owned(), pay_out.to_owned()],
                        body: cont,
                    }],
                    None,
                )
            };
            let is_invariant_culture = |v: &str| {
                if_else(
                    is_small(v),
                    bool_lit(false),
                    case_expr(
                        var(v),
                        vec![FrontendAlt {
                            tag: TAG_CULTURE_INFO,
                            ctor_name: "_CultureInfo".to_owned(),
                            bindings: Vec::new(),
                            body: bool_lit(true),
                        }],
                        Some(bool_lit(false)),
                    ),
                )
            };
            let compare = if_else(
                p2(P::Eq, var("ta"), int(0)),
                p2(P::Eq, var("tb"), int(0)),
                if_else(
                    p2(P::Eq, var("tb"), int(0)),
                    bool_lit(false),
                    if_else(
                        p2(P::Eq, var("ta"), int(1)),
                        bool_lit(false),
                        if_else(
                            p2(P::Eq, var("tb"), int(1)),
                            bool_lit(false),
                            if_else(
                                p2(P::Eq, var("pa"), var("pb")),
                                bool_lit(true),
                                if_else(
                                    is_invariant_culture("pa"),
                                    is_invariant_culture("pb"),
                                    bool_lit(false),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let body = classify("a", "ta", "pa", classify("b", "tb", "pb", compare));
            ctx.define(name, &["a", "b"], body);
        })
    }

    pub(super) fn object_reference_equals_pair(
        &mut self,
        a: FrontendExpr,
        a_ty: Option<&Ty>,
        b: FrontendExpr,
        b_ty: Option<&Ty>,
    ) -> TypedExpr {
        if a_ty.is_some_and(Self::is_value_type) || b_ty.is_some_and(Self::is_value_type) {
            // In .NET, `Object.ReferenceEquals` boxes value-type operands separately.
            return TypedExpr::scalar(let_in("_rea", a, let_in("_reb", b, bool_lit(false))))
                .of_type(&Ty::con(BOOL));
        }
        let is_lit_null = |e: &FrontendExpr, ty: Option<&Ty>| {
            is_null_literal(e)
                || (matches!(e, FrontendExpr::IntLit(0))
                    && !ty.is_some_and(Self::is_value_type)
                    && !ty.is_some_and(is_object))
        };
        let (a_null, b_null) = (is_lit_null(&a, a_ty), is_lit_null(&b, b_ty));
        if a_null && b_null {
            return TypedExpr::scalar(bool_lit(true)).of_type(&Ty::con(BOOL));
        }
        if b_null {
            let x = match a_ty {
                Some(ty) => TypedExpr::scalar(a).of_type(ty),
                None => TypedExpr::scalar(a),
            };
            return self.test_is_null(x);
        }
        if a_null {
            let x = match b_ty {
                Some(ty) => TypedExpr::scalar(b).of_type(ty),
                None => TypedExpr::scalar(b),
            };
            return self.test_is_null(x);
        }
        let is_culture = |t: &Ty| *t == Ty::con(CULTURE_INFO);
        if a_ty.is_some_and(is_object)
            || b_ty.is_some_and(is_object)
            || a_ty.is_some_and(is_culture)
            || b_ty.is_some_and(is_culture)
            || self.may_have_objects()
        {
            let helper = self.ref_eq_runtime();
            return TypedExpr::scalar(app(helper, vec![a, b])).of_type(&Ty::con(BOOL));
        }
        TypedExpr::scalar(p2(P::Eq, a, b)).of_type(&Ty::con(BOOL))
    }

    /// `System.Object.ReferenceEquals(a, b)` with .NET reference-identity semantics.
    pub(super) fn object_reference_equals(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(
                node,
                "unsupported call of `System.Object.ReferenceEquals`",
            ));
        };
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let (a_ty, b_ty) = match parts.as_slice() {
            [a, b] => (Some(*a), Some(*b)),
            _ => (None, None),
        };
        match &arg.expr {
            FrontendExpr::MakeCon {
                tag: TAG_TUPLE2,
                fields,
                ..
            } if fields.len() == 2 => Ok(self.object_reference_equals_pair(
                fields[0].clone(),
                a_ty,
                fields[1].clone(),
                b_ty,
            )),
            _ if parts.len() == 2 => {
                let [av, bv] = ["_rea", "_reb"].map(|n| self.fresh.fresh(n));
                let body = self
                    .object_reference_equals_pair(var(&av), a_ty, var(&bv), b_ty)
                    .expr;
                Ok(TypedExpr::scalar(case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec![av, bv],
                        body,
                    }],
                    None,
                ))
                .of_type(&Ty::con(BOOL)))
            }
            _ => Err(error_at(
                node,
                "unsupported call of `System.Object.ReferenceEquals`",
            )),
        }
    }

    /// The pattern `null` at `node`.
    pub(super) fn null_pattern(&mut self, node: &CstNode) -> Pat {
        let table = self.active_table();
        let ty = table.and_then(|t| t.get(place_of(node))).cloned();
        let is_known = ty.as_ref().is_some_and(is_determined);
        if ty.as_ref().is_some_and(is_object) {
            Pat::Test(
                self.null_test(true, self.place_literal(node)),
                Box::new(Pat::Wild),
            )
        } else if !is_known && self.may_have_objects() {
            Pat::Test(
                self.null_test(false, self.place_literal(node)),
                Box::new(Pat::Wild),
            )
        } else {
            Pat::Int(0)
        }
    }

    /// The function that tells whether a value is `null`, for an `obj` or for a value of a type
    /// that is not known.
    fn null_test(&mut self, is_object: bool, place: FrontendExpr) -> String {
        let is_null = self.is_null();
        let body = if is_object {
            self.open(var("x"), is_null)
        } else {
            let alts = vec![object_alt(is_null)];
            let other = case_expr(var("x"), alts, Some(bool_lit(false)));
            if_else(is_small("x"), p2(P::Eq, var("x"), int(0)), other)
        };
        let name = self.gen_sym("_rt_is_null");
        let name = self.fresh.fresh(&name);
        self.define(&name, &["x"], let_in("_place", place, body));
        name
    }

    /// Whether the object with the fields [`FIELDS`] is `null`. The value 0 of a type that is not
    /// known may be `null`.
    fn is_null(&mut self) -> FrontendExpr {
        let is_zero = p2(P::Eq, var("_value"), int(0));
        let is_zero = if_else(is_small("_value"), is_zero, bool_lit(false));
        let unknown = if_else(is_zero, self.stop_unknown(), bool_lit(false));
        if_else(is_kind(UNKNOWN), unknown, is_kind(NULL))
    }

    /// `l op r` when `op` is `=` or `<>`, one side is `null` and the other may be an `obj`.
    pub(super) fn compare_null(
        &mut self,
        op: &str,
        l: &TypedExpr,
        r: &TypedExpr,
    ) -> Option<TypedExpr> {
        if !["=", "<>"].contains(&op) || self.is_untyped() {
            return None;
        }
        let object = |e: &TypedExpr| e.ty.as_ref().is_some_and(is_object);
        let zero = |e: &TypedExpr| matches!(e.expr, FrontendExpr::IntLit(0));
        let is_unknown = l.ty.is_none() && r.ty.is_none();
        let (x, is_object) = if object(l) && is_null_literal(&r.expr) {
            (l, true)
        } else if object(r) && is_null_literal(&l.expr) {
            (r, true)
        } else if is_unknown && self.may_have_objects() && zero(r) {
            (l, false)
        } else if is_unknown && self.may_have_objects() && zero(l) {
            (r, false)
        } else {
            return None;
        };
        let test = app(self.null_test(is_object, str_lit("")), vec![x.expr.clone()]);
        Some(TypedExpr::scalar(if op == "=" {
            test
        } else {
            if_else(test, bool_lit(false), bool_lit(true))
        }))
    }

    /// What `null` is as a value of `ty`.
    fn of_null(&self, ty: &Ty) -> OfNull {
        let head = ty.head_con().unwrap_or_default();
        match head {
            OPTION => OfNull::Value(make_con(TAG_NONE, "None", Vec::new())),
            UNIT => OfNull::Value(unit()),
            STRING => OfNull::Value(int(0)), // default: `null`
            EXN | ARRAY | LAZY | SEQ => OfNull::Unsupported,
            _ if tuple_items(ty).is_some() => OfNull::Unsupported,
            _ => match self.runtime_kind(ty) {
                Some(RuntimeKind::Class { allows_null: true }) => OfNull::Value(int(0)), // default: `null`
                _ => OfNull::Raises,
            },
        }
    }

    /// The function `x :?> T` for the type `ty`, which `node` writes if it is a type.
    fn object_cast(&mut self, ty: &Ty, place: &CstNode, node: Option<&CstNode>) -> Option<String> {
        let target = self.target(ty, node)?;
        let exception = node.filter(|_| *ty == Ty::con(EXN)).map(|n| {
            let path = n.collect_text();
            let path: Vec<String> = path.split('.').map(|p| p.trim().to_owned()).collect();
            self.exception_named(&path).unwrap_or_default().to_owned()
        });
        let wanted = match exception {
            Some(name) => name,
            None => match self.class_type(ty) {
                Some(info) if ty.spine().1.is_empty() => shown_name(&info.runtime_name),
                _ => shown_name(&self.dotnet_name(ty)?),
            },
        };
        let of_null = match self.of_null(ty) {
            OfNull::Value(e) => e,
            OfNull::Raises => raise(
                NULL_REFERENCE,
                str_lit("Object reference not set to an instance of an object."),
            ),
            OfNull::Unsupported => {
                let why = format!("unsupported cast of `null` to `{wanted}`");
                let why = stop(&mut self.fresh, &why);
                let_in(self.fresh.fresh("_written"), rt_putstr(var("_place")), why)
            }
        };
        let shown = self.shown_object();
        let append = |x, y| p2(P::Append, x, y);
        let message = append(
            str_lit("Unable to cast object of type '"),
            app(
                shown,
                ["_place", "_kind", "_shown", "_value"].map(var).to_vec(),
            ),
        );
        let message = append(message, str_lit(format!("' to type '{wanted}'.")));
        let failure = raise(INVALID_CAST, message);
        let passes = self.passes(&target, true);
        let body = if_else(passes, var("_value"), failure);
        let body = if_else(is_kind(NULL), of_null, body);
        let body = self.open(var("x"), body);
        let name = self.gen_sym("_rt_cast");
        let name = self.fresh.fresh(&name);
        self.define(
            &name,
            &["x"],
            let_in("_place", self.place_literal(place), body),
        );
        Some(name)
    }

    /// The function that gives the name of the type of the value of an object for a message.
    fn shown_object(&mut self) -> String {
        let class_name = self.class_name();
        self.runtime("shown_type", |ctx, name| {
            let why = ctx.stop_unknown();
            let exception = FrontendAlt {
                tag: TAG_EXCEPTION,
                ctor_name: "_Exception".to_owned(),
                bindings: vec!["_name".to_owned(), "_message".to_owned()],
                body: var("_name"),
            };
            let of_class = app(class_name, vec![var("_value")]);
            let known = |ctx: &mut Self, text: FrontendExpr| {
                let shown = ctx.fresh.fresh("_text");
                let is_empty = p2(P::Eq, p1(P::StrLen, var(&shown)), int(0));
                let_in(&shown, text, if_else(is_empty, why.clone(), var(&shown)))
            };
            let of_class = known(ctx, of_class);
            let instance = case_expr(var("_value"), vec![exception], Some(of_class));
            let named = known(ctx, var("_shown"));
            let body = if_else(is_kind(INSTANCE), instance, named);
            ctx.define(name, &["_place", "_kind", "_shown", "_value"], body);
        })
    }

    /// `x :?> target` for an `obj`.
    pub(super) fn cast_object(
        &mut self,
        x: FrontendExpr,
        target: &CstNode,
    ) -> Result<TypedExpr, String> {
        let unsupported = || {
            let text = target.collect_text();
            error_at(target, &format!("unsupported cast `:?> {}`", text.trim()))
        };
        let ty = self.type_at(target).ok_or_else(unsupported)?;
        if is_object(&ty) {
            return Ok(TypedExpr::scalar(x).of_type(&ty));
        }
        let cast = self
            .object_cast(&ty, target, Some(target))
            .ok_or_else(unsupported)?;
        Ok(TypedExpr::scalar(app(cast, vec![x])).of_type(&ty))
    }

    /// `downcast x` at `node`, where the context needs a value of the type `ty`.
    pub(super) fn downcast_object(
        &mut self,
        x: FrontendExpr,
        ty: &Ty,
        node: &CstNode,
    ) -> Option<TypedExpr> {
        if is_object(ty) {
            return Some(TypedExpr::scalar(x).of_type(ty));
        }
        let cast = self.object_cast(ty, node, None)?;
        Some(TypedExpr::scalar(app(cast, vec![x])).of_type(ty))
    }

    /// The function `box`, `unbox` or `seq` of the library at the start of `atomic`, and the number of
    /// postfixes that its name takes.
    pub(super) fn object_function_at(
        &mut self,
        atomic: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<Option<(TypedExpr, usize)>, String> {
        let core = atomic.child_rule("AtomCore");
        let name = core.and_then(atomic_base_ident);
        let (Some(core), Some(name)) = (core, name) else {
            return Ok(None);
        };
        let is_library = ["box", "unbox", "seq"].contains(&name.as_str())
            && !env.contains_key(&name)
            && !self.is_untyped()
            && self.resolve_name(std::slice::from_ref(&name)).is_some()
            && !self.is_defined(&name);
        if !is_library {
            return Ok(None);
        }
        let table = self.active_table();
        let ty = table.and_then(|t| t.get(place_of(core))).cloned();
        let ty = ty.unwrap_or(Ty::Undetermined);
        // `seq` is the builder of `seq { ... }` too.
        if name == "seq" && !matches!(ty, Ty::Pi { .. }) {
            return Ok(None);
        }
        let why = format!("unsupported `{name}` for the type `{ty}`");
        let f = self.object_primitive(&name, core, &ty);
        f.map(|f| Some((f, 0))).ok_or_else(|| error_at(core, &why))
    }

    /// The type that the inference gives the value before the cast to `target` in `node`.
    pub(super) fn type_before(&self, node: &CstNode, target: &CstNode) -> Ty {
        let before = node
            .children
            .iter()
            .take_while(|c| !std::ptr::eq(*c, target))
            .filter(|c| c.kind == "HatExpr" || c.kind == "AppType")
            .last();
        let table = self.active_table();
        let ty = before.and_then(|b| table?.get(place_of(b)));
        ty.cloned().unwrap_or(Ty::Undetermined)
    }

    /// The function `box`, `unbox` or `seq` at `node` for the type that the inference gives it there.
    pub(super) fn object_primitive(
        &mut self,
        name: &str,
        node: &CstNode,
        ty: &Ty,
    ) -> Option<TypedExpr> {
        let (param, result) = match ty {
            Ty::Pi { dom, cod, .. } => ((**dom).clone(), (**cod).clone()),
            _ => (Ty::Undetermined, Ty::Undetermined),
        };
        let x = self.fresh.fresh("_x");
        let e = if name == "seq" {
            TypedExpr::scalar(var(&x)).of_type(&result)
        } else if name == "box" {
            self.as_object(&param, var(&x))
        } else if is_object(&result) {
            TypedExpr::scalar(var(&x)).of_type(&result)
        } else if is_determined(&result) {
            let cast = self.object_cast(&result, node, None)?;
            TypedExpr::scalar(app(cast, vec![var(&x)])).of_type(&result)
        } else {
            let why = format!(
                "{}{}",
                self.place_text(node),
                super::operators::undetermined("unbox")
            );
            TypedExpr::scalar(stop(&mut self.fresh, &why))
        };
        let closure = self.lift_closure(vec![x], e.expr, &BTreeSet::new());
        Some(TypedExpr::scalar(closure).of_type(ty))
    }
}
