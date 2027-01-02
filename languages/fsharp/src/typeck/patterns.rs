//! The types of patterns and of type annotations (ADR 0303).

use super::syntax::constant;
use super::{
    ARRAY, BIGINT, BOOL, CHAR, CULTURE_INFO, DICTIONARY, EXN, FLOAT, FLOAT32, HASH_SET,
    IDICTIONARY, INT, Infer, Kind, LAZY, LIST, NUMBER_STYLES, OBJ, OPTION, REF, REGEX,
    REGEX_OPTIONS, RESIZE_ARRAY, RESULT, SEQ, STRING, STRING_BUILDER, STRING_COMPARISON,
    STRING_SPLIT_OPTIONS, Scheme, TESTED, TEXT_READER, UNICODE_CATEGORY, UNIT, VALUE_OPTION,
    builtin_enum_value, is_regex, of, tuple,
};
use crate::lower::{ActiveCase, ActiveKind};
use crate::lower::{
    exception_type, find_first_token_kind, is_array_form, is_list_form, is_unit_form,
    only_child_rule, operator_name, type_key,
};
use mimoid_lang_common::infer::place_of;
use mimoid_lang_common::names::{LiteralValue, ModulePath};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeMap;

/// The type of the pattern `n` when the whole of it is `:? T`.
pub(crate) fn whole_type_test(n: &CstNode) -> Option<&CstNode> {
    [
        "PatternAnd",
        "PatternTuple",
        "PatternTyped",
        "PatternCons",
        "PatternApp",
        "AtomicPattern",
        "AppType",
    ]
    .iter()
    .try_fold(n, |n, k| only_child_rule(n, k))
}

pub(super) fn split_path(text: &str) -> Vec<String> {
    text.split('.').map(|p| p.trim().to_owned()).collect()
}

/// The type constructor of F# with the name `name`, and the number of its arguments.
pub(super) fn known_type(name: &str) -> Option<(&'static str, usize)> {
    Some(match name {
        "int" | "int32" | "Int32" => (INT, 0),
        "int64" | "Int64" => ("int64", 0),
        "int16" | "Int16" => ("int16", 0),
        "sbyte" | "int8" | "SByte" => ("sbyte", 0),
        "byte" | "uint8" | "Byte" => ("byte", 0),
        "uint16" | "UInt16" => ("uint16", 0),
        "uint32" | "uint" | "UInt32" => ("uint32", 0),
        "uint64" | "UInt64" => ("uint64", 0),
        "bigint" | "BigInteger" => (BIGINT, 0),
        "nativeint" => ("nativeint", 0),
        "unativeint" => ("unativeint", 0),
        "float" | "double" | "Double" => (FLOAT, 0),
        "float32" | "single" | "Single" => (FLOAT32, 0),
        "bool" | "Boolean" => (BOOL, 0),
        "char" | "Char" => (CHAR, 0),
        "string" | "String" => (STRING, 0),
        "unit" => (UNIT, 0),
        "obj" | "Object" => (OBJ, 0),
        "exn" | "Exception" => (EXN, 0),
        "list" | "List" => (LIST, 1),
        "array" => (ARRAY, 1),
        "option" | "Option" => (OPTION, 1),
        "voption" | "ValueOption" => (VALUE_OPTION, 1),
        "seq" | "IEnumerable" => (SEQ, 1),
        "ref" => (REF, 1),
        "Lazy" => (LAZY, 1),
        "StringBuilder" => (STRING_BUILDER, 0),
        "StringComparison" => (STRING_COMPARISON, 0),
        "StringSplitOptions" => (STRING_SPLIT_OPTIONS, 0),
        "Regex" => (REGEX, 0),
        "RegexOptions" => (REGEX_OPTIONS, 0),
        "NumberStyles" => (NUMBER_STYLES, 0),
        "CultureInfo" => (CULTURE_INFO, 0),
        "TextReader" | "StringReader" => (TEXT_READER, 0),
        "StringWriter" => ("System.IO.StringWriter", 0),
        "TextWriter" => ("System.IO.TextWriter", 0),
        "UnicodeCategory" => (UNICODE_CATEGORY, 0),
        "HashSet" => (HASH_SET, 1),
        "ResizeArray" => (RESIZE_ARRAY, 1),
        "Dictionary" => (DICTIONARY, 2),
        "IDictionary" => (IDICTIONARY, 2),
        "Result" => (RESULT, 2),
        "Map" => ("Map", 2),
        "Set" => ("Set", 1),
        _ => return None,
    })
}

impl Infer<'_> {
    /// The modules in which an unqualified name is looked up, in order.
    fn enclosing_modules(&self) -> Vec<ModulePath> {
        let path = &self.names.module_path;
        std::iter::once(path.clone())
            .chain(path.ancestors())
            .chain([ModulePath::default()])
            .flat_map(|m| {
                let auto = self.names.auto_opened(&m);
                std::iter::once(m).chain(auto)
            })
            .chain(self.names.opens.iter().rev().cloned())
            .collect()
    }

    /// The path of the declared type that `parts` names, which end with its key (ADR 0324).
    pub(super) fn find_type(&self, parts: &[String]) -> Option<String> {
        let (name, qualifier) = parts.split_last()?;
        let modules = if qualifier.is_empty() {
            self.enclosing_modules()
        } else {
            self.names
                .resolve_module_ref(qualifier, true)
                .into_iter()
                .collect()
        };
        modules
            .iter()
            .map(|m| m.child(name).dotted())
            .find(|p| self.type_def(p).is_some())
    }

    /// The type that `parts` names, applied to `args`.
    fn named_type(&mut self, node: &CstNode, parts: &[String], args: Vec<Ty>) -> Ty {
        let Some(name) = parts.last() else {
            return Ty::Undetermined;
        };
        let mut key = parts.to_vec();
        if let Some(last) = key.last_mut() {
            *last = type_key(name, args.len());
        }
        if let Some(path) = self.find_type(&key) {
            let (params, kind) = self
                .type_def(&path)
                .map(|d| (d.params.clone(), d.kind.clone()))
                .unwrap_or_default();
            return match kind {
                Kind::Abbreviation(t) => {
                    t.subst_vars(&params.into_iter().zip(args).collect::<BTreeMap<_, _>>())
                }
                _ => Ty::apps(Ty::con(&path), args),
            };
        }
        match known_type(name) {
            // The argument of a number is a unit of measure.
            Some((con, 0)) => Ty::con(con),
            Some((LIST, 1)) if name == "List" && self.opens_generic_collections => {
                self.undetermined(node, "the .NET type `List`".to_owned())
            }
            Some((con, n)) if args.is_empty() => {
                Ty::apps(Ty::con(con), (0..n).map(|_| self.s.fresh()).collect())
            }
            Some((con, n)) if args.len() == n => Ty::apps(Ty::con(con), args),
            _ if exception_type(parts).is_some() => Ty::con(EXN),
            _ => self.undetermined(node, format!("the type `{}`", parts.join("."))),
        }
    }

    /// The type that an annotation gives.
    pub(super) fn annotation(&mut self, n: &CstNode) -> Ty {
        match n.kind.as_str() {
            "TypeWithConstraints" => n
                .child_rule("Type")
                .map_or(Ty::Undetermined, |t| self.annotation(t)),
            "Type" => {
                let Some(dom) = n.child_rule("TupleType").map(|t| self.annotation(t)) else {
                    return Ty::Undetermined;
                };
                match n.child_rule("Type") {
                    Some(cod) => Ty::arrow(dom, self.annotation(cod)),
                    None => dom,
                }
            }
            "TupleType" => {
                let items: Vec<Ty> = n
                    .child_rules("TupleElemType")
                    .into_iter()
                    .filter_map(|t| t.child_rule("AppType"))
                    .map(|t| self.annotation(t))
                    .collect();
                match items.len() {
                    1 => items.into_iter().next().unwrap_or(Ty::Undetermined),
                    // A quotient of units of measure
                    _ if n.has_token("/") => Ty::Undetermined,
                    _ => tuple(items),
                }
            }
            "AppType" => {
                let Some(atom) = n.child_rule("AtomType") else {
                    return Ty::Undetermined;
                };
                let base = self.annotation(atom);
                n.child_rules("PostType")
                    .into_iter()
                    .fold(base, |t, post| self.postfix_type(t, post))
            }
            "AtomType" => self.atom_type(n),
            _ => Ty::Undetermined,
        }
    }

    fn postfix_type(&mut self, t: Ty, post: &CstNode) -> Ty {
        if let Some(name) = post.child_rule("LongIdentNoSp") {
            return self.named_type(post, &split_path(&name.collect_text()), vec![t]);
        }
        let text: String = post.collect_text().split_whitespace().collect();
        if text == "[]" {
            of(ARRAY, t)
        } else {
            Ty::Undetermined
        }
    }

    fn atom_type(&mut self, n: &CstNode) -> Ty {
        if let Some(v) = n.child_rule("Typar") {
            return self.type_variable(v.collect_text().trim());
        }
        if let Some(name) = n.child_rule("LongIdentNoSp") {
            let args = n
                .child_rule("TypeArgsAdj")
                .and_then(|a| a.child_rule("TypeArgList"))
                .map(|l| l.child_rules("TypeArg"))
                .unwrap_or_default()
                .into_iter()
                .map(|a| {
                    a.child_rule("Type")
                        .map_or(Ty::Undetermined, |t| self.annotation(t))
                })
                .collect();
            return self.named_type(n, &split_path(&name.collect_text()), args);
        }
        if let Some(inner) = n.child_rule("AtomType") {
            // `#T` is any type that is a `T`.
            let _ = self.annotation(inner);
            return self.s.fresh();
        }
        match n.child_rules("Type").as_slice() {
            [one] => self.annotation(one),
            _ if n.collect_text().trim() == "_" => self.s.fresh(),
            _ => Ty::Undetermined,
        }
    }

    /// A type variable of an annotation: the parameter of the declared type, or a type that
    /// the declaration determines.
    pub(super) fn type_variable(&mut self, name: &str) -> Ty {
        let name = name.trim_start_matches(['\'', '^']);
        if name == "_" {
            return self.s.fresh();
        }
        if let Some(t) = self.type_vars.get(name) {
            return t.clone();
        }
        let t = self.s.fresh();
        self.type_vars.insert(name.to_owned(), t.clone());
        t
    }

    fn bind(&mut self, name: &str, ty: &Ty) {
        self.locals
            .push((name.to_owned(), Scheme::mono(ty.clone())));
    }

    /// Bind the variables of the pattern `n` of a value of the type `t`.
    pub(super) fn pattern(&mut self, n: &CstNode, t: &Ty) {
        match n.kind.as_str() {
            "HeadPattern" => {
                if let Some(p) = n.child_rule("Pattern") {
                    self.pattern(p, t);
                }
            }
            "Pattern" => {
                let left = n.child_rule("PatternOr");
                if let Some(p) = left {
                    self.pattern(p, t);
                }
                if let Some(p) = n.child_rule("Pattern") {
                    // The value that passes the test `:? T` is a `T`.
                    let tested = left.and_then(whole_type_test).map(|t| self.annotation(t));
                    let tested = tested.filter(|t| *t != Ty::Undetermined);
                    self.pattern(p, tested.as_ref().unwrap_or(t));
                }
            }
            "PatternOr" => self.alternatives(n, t),
            "PatternAnd" => {
                for p in n.child_rules("PatternTuple") {
                    self.pattern(p, t);
                }
            }
            "PatternTuple" => {
                let items = n.child_rules("PatternTyped");
                if let [one] = items.as_slice() {
                    return self.pattern(one, t);
                }
                let types: Vec<Ty> = items.iter().map(|_| self.s.fresh()).collect();
                self.same(n, t, &tuple(types.clone()));
                for (p, ty) in items.into_iter().zip(&types) {
                    self.pattern(p, ty);
                }
            }
            "PatternTyped" => {
                let Some(p) = n.child_rule("PatternCons") else {
                    return;
                };
                match n.child_rule("TypeWithConstraints") {
                    Some(a) => {
                        let ty = self.annotation(a);
                        self.same(n, t, &ty);
                        self.pattern(p, &ty);
                    }
                    None => self.pattern(p, t),
                }
            }
            "PatternCons" => {
                let Some(head) = n.child_rule("PatternApp") else {
                    return;
                };
                let Some(tail) = n.child_rule("PatternCons") else {
                    return self.pattern(head, t);
                };
                let item = self.s.fresh();
                self.same(n, t, &of(LIST, item.clone()));
                self.pattern(head, &item);
                self.pattern(tail, t);
            }
            "PatternApp" => self.applied_pattern(n, t),
            "AtomicPattern" => self.atomic_pattern(n, t),
            _ => {}
        }
    }

    /// `p1 | p2`: every alternative binds the same variables.
    fn alternatives(&mut self, n: &CstNode, t: &Ty) {
        let start = self.locals.len();
        for (i, p) in n.child_rules("PatternAnd").into_iter().enumerate() {
            let mark = self.locals.len();
            self.pattern(p, t);
            if i == 0 {
                continue;
            }
            for (name, scheme) in self.locals.split_off(mark) {
                let first = self.locals[start..]
                    .iter()
                    .find(|(m, _)| *m == name)
                    .map(|(_, s)| s.ty.clone());
                match first {
                    Some(ty) => {
                        self.same(p, &ty, &scheme.ty);
                    }
                    None => self.locals.push((name, scheme)),
                }
            }
        }
    }

    fn applied_pattern(&mut self, n: &CstNode, t: &Ty) {
        let args = n.child_rules("AtomicPattern");
        let Some(head) = n
            .child_rule("PatternHead")
            .or_else(|| n.child_rule("LongIdentNoSp"))
        else {
            if let [one] = args.as_slice() {
                self.pattern(one, t);
            }
            return;
        };
        let name = head.collect_text().trim().to_owned();
        if let Some(case) = self
            .names
            .active_case(&name)
            .or_else(|| self.local_active_case(&name))
        {
            return self.active_pattern(n, &name, &case, &args, t);
        }
        let ctor = self.constructor(&split_path(&name)).or_else(|| {
            let item = self.s.fresh();
            (name == LAZY).then(|| Ty::arrow(item.clone(), of(LAZY, item)))
        });
        let Some(ctor) = ctor else {
            let unknown = self.undetermined(head, format!("the pattern `{name}`"));
            return args.into_iter().for_each(|p| self.pattern(p, &unknown));
        };
        match self.s.shallow(&ctor) {
            Ty::Pi { dom, cod, .. } => {
                self.same(n, t, &cod);
                match args.as_slice() {
                    [one] => self.pattern(one, &dom),
                    many => many.iter().for_each(|p| self.pattern(p, &Ty::Undetermined)),
                }
            }
            other => {
                self.same(n, t, &other);
                args.into_iter()
                    .for_each(|p| self.pattern(p, &Ty::Undetermined));
            }
        }
    }

    fn local_active_case(&mut self, name: &str) -> Option<ActiveCase> {
        if name.contains('.') {
            return None;
        }
        let partial_key = format!("(|{name}|_|)");
        if let Some(scheme) = self.local(&partial_key) {
            let mut cur = self.s.shallow(&scheme.ty);
            let mut params = 0usize;
            while let Ty::Pi { cod, .. } = cur {
                params += 1;
                let next = self.s.shallow(&cod);
                if next.head_con() == Some(OPTION) {
                    break;
                }
                cur = next;
            }
            return Some(ActiveCase {
                fn_sym: partial_key,
                params: params.max(1),
                kind: ActiveKind::Partial,
            });
        }
        let single_key = format!("(|{name}|)");
        let scheme = self.local(&single_key)?;
        let mut cur = self.s.shallow(&scheme.ty);
        let mut params = 0usize;
        while let Ty::Pi { cod, .. } = cur {
            params += 1;
            cur = self.s.shallow(&cod);
        }
        Some(ActiveCase {
            fn_sym: single_key,
            params: params.max(1),
            kind: ActiveKind::Single,
        })
    }

    /// The case `name` of an active pattern (ADR 0063): the function takes the arguments and
    /// the matched value, and returns the cases, or an option when the pattern is partial.
    fn active_pattern(
        &mut self,
        n: &CstNode,
        name: &str,
        case: &ActiveCase,
        args: &[&CstNode],
        t: &Ty,
    ) {
        let name = name.rsplit('.').next().unwrap_or(name).trim();
        let mut f = match self
            .local(&case.fn_sym)
            .cloned()
            .or_else(|| self.value(&case.fn_sym).cloned())
        {
            Some(scheme) => scheme.instantiate(&mut self.s),
            None => Ty::Undetermined,
        };
        let before = case.params.saturating_sub(1);
        for i in 0..case.params {
            f = match self.s.shallow(&f) {
                Ty::Pi { dom, cod, .. } => {
                    if i == before {
                        self.same(n, t, &dom);
                    }
                    *cod
                }
                _ => Ty::Undetermined,
            };
        }
        let f = self.s.shallow(&f);
        let part = match case.kind {
            ActiveKind::Choice { .. } => {
                let index = match f.head_con().and_then(|c| c.strip_prefix("active:")) {
                    Some(cases) => cases.split('|').skip(1).position(|c| c == name),
                    None => Some(0),
                };
                index
                    .and_then(|i| f.spine().1.get(i).map(|&p| p.clone()))
                    .unwrap_or(Ty::Undetermined)
            }
            ActiveKind::Partial => {
                let part = self.s.fresh();
                self.same(n, &f, &of(OPTION, part.clone()));
                self.s.shallow(&part)
            }
            ActiveKind::Single => f,
        };
        for p in args.iter().skip(before) {
            self.pattern(p, &part);
        }
    }

    fn atomic_pattern(&mut self, n: &CstNode, t: &Ty) {
        if let Some(p) = n.child_rule("Pattern") {
            return self.pattern(p, t);
        }
        if let Some(target) = n.child_rule("AppType") {
            // The lowering compares the type of the value with the type of the test.
            self.table.record(place_of(n), t.clone());
            return self.tested_type(target);
        }
        if let Some(p) = n.child_rule("AtomicPattern") {
            return self.pattern(p, t);
        }
        if let Some(c) = n.child_rule("SConst") {
            if c.collect_text().trim() != "null" {
                self.same(n, t, &constant(&c.collect_text()));
            } else {
                self.table.record(place_of(n), t.clone());
            }
            return;
        }
        if let Some(fields) = n.child_rule("FieldPatterns") {
            for f in fields.child_rules("FieldPattern") {
                if let (Some(name), Some(p)) = (f.child_rule("LongIdent"), f.child_rule("Pattern"))
                {
                    let path = split_path(&name.collect_text());
                    let ty = self.field(f, t, path.last().map_or("", String::as_str));
                    self.pattern(p, &ty);
                }
            }
            return;
        }
        if let Some(fields) = n.child_rule("NamedFieldPatterns") {
            for f in fields.child_rules("NamedFieldPattern") {
                if let Some(p) = f.child_rule("Pattern") {
                    let unknown = self.undetermined(f, "a named field pattern".to_owned());
                    self.pattern(p, &unknown);
                }
            }
            return;
        }
        if is_list_form(n) || is_array_form(n) {
            let item = self.s.fresh();
            let con = if is_list_form(n) { LIST } else { ARRAY };
            self.same(n, t, &of(con, item.clone()));
            for p in n
                .child_rule("PatternList")
                .map(|l| l.child_rules("Pattern"))
                .unwrap_or_default()
            {
                self.pattern(p, &item);
            }
            return;
        }
        if let Some(name) = n.child_rule("LongIdent") {
            return self.named_pattern(n, name.collect_text().trim(), t);
        }
        if let Some(name) = operator_name(n) {
            self.bind(&name, t);
        } else if is_unit_form(n) {
            self.same(n, t, &Ty::con(UNIT));
        } else if let Some(name) = n.child_rule("IdentTok") {
            // `?x` is an optional argument: parameter slot type is `t`, local is `t option`.
            let name = name.collect_text().trim().to_owned();
            self.bind(&name, &of(OPTION, t.clone()));
        }
    }

    /// Record the type `target` of a test `:? T` when a value of the type `T` always passes the
    /// test: `T` is a class, and `null` is not one of its values.
    pub(super) fn tested_type(&mut self, target: &CstNode) {
        let ty = self.annotation(target);
        let is_class = ty
            .head_con()
            .and_then(|c| self.type_def(c))
            .is_some_and(|d| matches!(d.kind, Kind::Class) && !d.allows_null);
        let ty = if is_class { ty } else { of(TESTED, ty) };
        self.table.record(place_of(target), ty);
    }

    /// Record the type `exn` of the handlers `:? exn`, which take every exception. An exception
    /// that was raised is not `null`.
    pub(super) fn handlers(&mut self, clauses: &CstNode) {
        let whole = [
            "Pattern",
            "PatternOr",
            "PatternAnd",
            "PatternTuple",
            "PatternTyped",
            "PatternCons",
            "PatternApp",
            "AtomicPattern",
            "AppType",
        ];
        for clause in clauses
            .child_rule("ClausesAt")
            .map(|c| c.child_rules("Clause"))
            .unwrap_or_default()
        {
            if let Some(target) = whole.iter().try_fold(clause, |n, k| only_child_rule(n, k)) {
                let ty = self.annotation(target);
                if ty == Ty::con(EXN) {
                    self.table.record(place_of(target), ty);
                }
            }
        }
    }

    /// A name in a pattern: a literal, a constructor without fields, or a variable.
    fn named_pattern(&mut self, n: &CstNode, name: &str, t: &Ty) {
        let path = split_path(name);
        if let Some(case) = self
            .names
            .active_case(name)
            .or_else(|| self.local_active_case(name))
        {
            return self.active_pattern(n, name, &case, &[], t);
        }
        if let Some(ty) = self.literal(&path) {
            self.same(n, t, &ty);
        } else if let Some(ctor) = self.constructor(&path) {
            if !matches!(ctor, Ty::Pi { .. }) {
                self.same(n, t, &ctor);
            }
        } else if path.len() == 1 {
            self.bind(name, t);
        }
    }

    /// Expand a type abbreviation prefix for `System.Text.RegularExpressions.Regex`, e.g. `R`
    /// where `type R = System.Text.RegularExpressions.Regex`.
    pub(super) fn is_regex_path(&self, path: &[String]) -> bool {
        if is_regex(path) {
            return true;
        }
        let [alias] = path else {
            return false;
        };
        let Some(p) = self.find_type(std::slice::from_ref(alias)) else {
            return false;
        };
        let Some(Kind::Abbreviation(Ty::Con(target))) = self.type_def(&p).map(|d| &d.kind) else {
            return false;
        };
        target == REGEX || is_regex(&target.split('.').map(str::to_owned).collect::<Vec<_>>())
    }

    /// Expand a type abbreviation prefix for a known .NET enum constant, e.g. `RO.Compiled`
    /// where `type RO = System.Text.RegularExpressions.RegexOptions`.
    pub(super) fn builtin_enum_member(&self, path: &[String]) -> Option<(&'static str, i64)> {
        if let Some(found) = builtin_enum_value(path) {
            return Some(found);
        }
        let [alias, member] = path else {
            return None;
        };
        let p = self.find_type(std::slice::from_ref(alias))?;
        let Kind::Abbreviation(Ty::Con(target)) = &self.type_def(&p)?.kind else {
            return None;
        };
        let mut expanded: Vec<String> = target.split('.').map(str::to_owned).collect();
        expanded.push(member.clone());
        builtin_enum_value(&expanded)
    }

    /// The type of the literal or the enumeration case `path`.
    pub(super) fn literal(&mut self, path: &[String]) -> Option<Ty> {
        let Some(value) = self.names.lookup_literal(path, true) else {
            return self.builtin_enum_member(path).map(|(ty, _)| Ty::con(ty));
        };
        if let Some((_, qualifier)) = path.split_last()
            && let Some(mut p) = self.find_type(qualifier)
        {
            while let Some(def) = self.type_def(&p) {
                match &def.kind {
                    Kind::Enum => return Some(Ty::con(&p)),
                    Kind::Abbreviation(Ty::Con(target)) if target != &p => {
                        p = target.clone();
                    }
                    _ => break,
                }
            }
        }
        Some(match value {
            LiteralValue::Int(_) => self.declared_type(path).unwrap_or_else(|| Ty::con(INT)),
            LiteralValue::Real(_) => self.declared_type(path).unwrap_or_else(|| Ty::con(FLOAT)),
            LiteralValue::Unknown => self.declared_type(path).unwrap_or(Ty::Undetermined),
            LiteralValue::Bool(_) => Ty::con(BOOL),
            LiteralValue::Str(_) => Ty::con(STRING),
        })
    }

    /// The type of the value that `path` names in a module.
    fn declared_type(&self, path: &[String]) -> Option<Ty> {
        let r = self.names.resolve_name(path)?;
        Some(self.value(r.symbol())?.ty.clone())
    }

    /// The type of the constructor `path`: a function of its fields, or its value.
    pub(super) fn constructor(&mut self, path: &[String]) -> Option<Ty> {
        let Some((sym, ..)) = self.names.resolve_pattern_ctor(path) else {
            return (path == ["Failure"]).then(|| Ty::arrow(Ty::con(STRING), Ty::con(EXN)));
        };
        if let Some(scheme) = self.value(&sym).cloned() {
            return Some(scheme.instantiate(&mut self.s));
        }
        let (a, e) = (self.s.fresh(), self.s.fresh());
        let result = |a: &Ty, e: &Ty| Ty::apps(Ty::con(RESULT), vec![a.clone(), e.clone()]);
        Some(match sym.as_str() {
            "None" => of(OPTION, a),
            "Some" => Ty::arrow(a.clone(), of(OPTION, a)),
            "ValueNone" => of(VALUE_OPTION, a),
            "ValueSome" => Ty::arrow(a.clone(), of(VALUE_OPTION, a)),
            "Ok" => Ty::arrow(a.clone(), result(&a, &e)),
            "Error" => Ty::arrow(e.clone(), result(&a, &e)),
            _ => Ty::Undetermined,
        })
    }

    /// The type of the field `name` of a value of the type `t`. When the type is not known
    /// yet, it is the last record with such a field.
    pub(super) fn field(&mut self, node: &CstNode, t: &Ty, name: &str) -> Ty {
        if self.is_unsolved(t)
            && let Some(record) = self.record_with(&[name])
        {
            self.same(node, t, &record);
        }
        self.member(node, t, name)
    }

    /// The names of the variable of a pattern that is only a variable.
    pub(super) fn pattern_variable(n: &CstNode) -> Option<String> {
        let text = n.collect_text();
        let tok = find_first_token_kind(n, "IdentText")?;
        (text.trim().trim_matches('`') == tok.text.trim_matches('`')).then(|| tok.text.clone())
    }
}
