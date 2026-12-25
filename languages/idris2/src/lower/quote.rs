//! The quotations `` `(e) ``, `` `{n} `` and `` `[ds] `` (ADR 0323, section 5).
//!
//! A quotation becomes an expression that makes the value with the constructors of
//! `Language.Reflection.TTImp` and `Language.Reflection.TT`. The value is what `Idris.Desugar` of
//! the compiler makes of the source.

use super::tables::{self, FixityMap};
use super::{ClauseArg, OpTree, extract_clause_lhs_from_ca, split_op_expr_base, split_prefix};
use mimoid_lang_common::peghs::{CstNode, Span};
use std::fmt::Write;

const TT: &str = "Language.Reflection.TT.";
const IMP: &str = "Language.Reflection.TTImp.";

/// A line and a column from 0.
type Place = (u32, u32);

/// A place in the source. One of code that the compiler adds is virtual, and joins no other.
#[derive(Clone, Copy)]
struct Fc {
    places: Option<(Place, Place)>,
    is_virtual: bool,
}

const EMPTY: Fc = Fc {
    places: None,
    is_virtual: true,
};

impl Fc {
    fn added(self) -> Fc {
        Fc {
            is_virtual: true,
            ..self
        }
    }

    /// The place from the start of `self` to the end of `end`.
    fn to(self, end: Fc) -> Fc {
        match (self.places, end.places) {
            (Some((a, _)), Some((_, b))) => Fc {
                places: Some((a, b)),
                is_virtual: false,
            },
            _ => self,
        }
    }

    /// The place of a call of `self` with `arg`.
    fn join(self, arg: Fc) -> Fc {
        match (self.places, arg.places) {
            (Some((a, b)), Some((c, d))) if !self.is_virtual && !arg.is_virtual => Fc {
                places: Some((a.min(c), b.max(d))),
                is_virtual: false,
            },
            _ => self,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Nm {
    Basic(String),
    Field(String),
    /// The namespace from the innermost part, and the name.
    In(Vec<String>, Box<Nm>),
    Made(&'static str, u32),
}

impl Nm {
    fn read(text: &str) -> Nm {
        let text = text.trim();
        let plain = |t: &str| {
            let t = t.trim();
            match t.strip_prefix('.') {
                Some(field) if field.starts_with(char::is_alphabetic) => {
                    Nm::Field(field.to_owned())
                }
                _ => Nm::Basic(t.to_owned()),
            }
        };
        let (ns, name) = if let Some(open) = text.find('(') {
            let inner = text[open + 1..].trim_end().trim_end_matches(')');
            // `(.))` has no such form, so the operator is all that is left.
            (text[..open].trim_end_matches('.'), plain(inner))
        } else if text.starts_with('.') {
            ("", plain(text))
        } else if let Some((ns, name)) = text.rsplit_once('.')
            && !ns.is_empty()
            && !name.is_empty()
            && text.starts_with(char::is_alphabetic)
        {
            (ns, Nm::Basic(name.to_owned()))
        } else {
            ("", Nm::Basic(text.to_owned()))
        };
        if ns.is_empty() {
            return name;
        }
        Nm::In(ns.rsplit('.').map(str::to_owned).collect(), Box::new(name))
    }

    /// The name, if a pattern or a type binds it.
    fn bindable(&self) -> Option<&str> {
        match self {
            Nm::Basic(s) if s.starts_with(|c: char| c.is_lowercase()) => Some(s),
            _ => None,
        }
    }

    fn write(&self, out: &mut String) {
        match self {
            Nm::Basic(s) => write!(out, "({TT}UN ({TT}Basic {}))", string(s)),
            Nm::Field(s) => write!(out, "({TT}UN ({TT}Field {}))", string(s)),
            Nm::Made(s, i) => write!(out, "({TT}MN {} {i})", string(s)),
            Nm::In(ns, n) => {
                let ns: Vec<String> = ns.iter().map(|s| string(s)).collect();
                let _ = write!(out, "({TT}NS ({TT}MkNS [{}]) ", ns.join(", "));
                n.write(out);
                write!(out, ")")
            }
        }
        .expect("writing to a string succeeds");
    }
}

/// `s` as a literal.
fn string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[derive(Clone)]
enum Info {
    Explicit,
    Implicit,
    Auto,
    Default(Box<Imp>),
}

#[derive(Clone, Copy)]
enum Binding {
    Pi,
    Lam,
}

#[derive(Clone, Copy)]
enum Call {
    Plain,
    Auto,
    With,
}

/// A term, as `TTImp` has it. A call keeps the function, and `Unary` the name of the constructor.
#[derive(Clone)]
enum Imp {
    Var(Fc, Nm),
    BindVar(Fc, Nm),
    Bind(Fc, Binding, &'static str, Info, Option<Nm>, Box<[Imp; 2]>),
    Let(Fc, Fc, &'static str, Nm, Box<[Imp; 3]>),
    Case(Fc, Box<[Imp; 2]>, Vec<Clause>),
    Local(Fc, Vec<Decl>, Box<Imp>),
    Update(Fc, Vec<Field>, Box<Imp>),
    App(Fc, Call, Box<[Imp; 2]>),
    Named(Fc, Nm, Box<[Imp; 2]>),
    /// The default, or none for the first of the terms that has a type.
    Alternatives(Fc, Option<Box<Imp>>, Vec<Imp>),
    Rewrite(Fc, Box<[Imp; 2]>),
    As(Fc, Fc, Nm, Box<Imp>),
    /// The constructor, what it has before the term, and the term.
    Unary(Fc, &'static str, String, Box<Imp>),
    /// The constructor and what it has after the place.
    Leaf(Fc, &'static str, String),
    /// The value of the unquoted expression of this number.
    Unquote(Fc, usize),
}

#[derive(Clone)]
struct Clause {
    at: Fc,
    lhs: Imp,
    /// None of `impossible`.
    rhs: Option<Imp>,
}

#[derive(Clone)]
struct Field {
    path: Vec<String>,
    is_function: bool,
    value: Imp,
}

#[derive(Clone)]
struct Signature {
    at: Fc,
    name_at: Fc,
    name: Nm,
    ty: Imp,
}

#[derive(Clone)]
enum Decl {
    Claim {
        at: Fc,
        count: &'static str,
        visibility: &'static str,
        options: Vec<String>,
        signature: Signature,
    },
    Def(Fc, Nm, Vec<Clause>),
    Data {
        at: Fc,
        body_at: Fc,
        visibility: Option<&'static str>,
        totality: Option<&'static str>,
        name: Nm,
        ty: Imp,
        constructors: Vec<Signature>,
    },
}

use Imp::{Alternatives, App, Bind, BindVar, Case, Leaf, Let, Local, Named, Unary, Var};

impl Imp {
    fn at(&self) -> Fc {
        match self {
            Var(at, ..)
            | BindVar(at, ..)
            | Bind(at, ..)
            | Let(at, ..)
            | Case(at, ..)
            | Local(at, ..)
            | Imp::Update(at, ..)
            | App(at, ..)
            | Named(at, ..)
            | Alternatives(at, ..)
            | Imp::Rewrite(at, ..)
            | Imp::As(at, ..)
            | Unary(at, ..)
            | Leaf(at, ..)
            | Imp::Unquote(at, _) => *at,
        }
    }

    fn var(at: Fc, name: &str) -> Imp {
        Var(at, Nm::read(name))
    }

    /// `f x` at `at`.
    fn app(at: Fc, f: Imp, x: Imp) -> Imp {
        App(at, Call::Plain, Box::new([f, x]))
    }

    /// `f` of `args`, where the places of the parts give those of the calls.
    fn apply(f: Imp, args: Vec<Imp>) -> Imp {
        args.into_iter()
            .fold(f, |f, x| Imp::app(f.at().join(x.at()), f, x))
    }

    fn implicit(at: Fc, binds: bool) -> Imp {
        Leaf(at, "Implicit", if binds { "True" } else { "False" }.into())
    }

    fn literal(at: Fc, from: &str, constant: String) -> Imp {
        let value = Leaf(at, "IPrimVal", constant);
        Imp::app(at.added(), Imp::var(at.added(), from), value)
    }

    fn lambda(at: Fc, name: Option<Nm>, ty: Imp, body: Imp) -> Imp {
        let parts = Box::new([ty, body]);
        Bind(at, Binding::Lam, "MW", Info::Explicit, name, parts)
    }

    /// The names that a pattern or a type binds where a name of `env` is not one of them. A name
    /// that is called is not bound, and `is_arg` tells whether the term is an argument.
    fn bindable(&self, is_arg: bool, env: &[String], out: &mut Vec<String>) {
        match self {
            Var(_, name) => {
                if is_arg
                    && let Some(x) = name.bindable()
                    && !env.iter().chain(&*out).any(|y| y == x)
                {
                    out.push(x.to_owned());
                }
            }
            Bind(_, _, _, _, name, parts) => {
                parts[0].bindable(true, env, out);
                let mut env = env.to_vec();
                env.extend(name.iter().filter_map(Nm::bindable).map(str::to_owned));
                parts[1].bindable(true, &env, out);
            }
            App(_, _, parts) | Named(_, _, parts) => {
                parts[0].bindable(false, env, out);
                parts[1].bindable(true, env, out);
            }
            Imp::As(_, _, name, p) => {
                out.extend(name.bindable().map(str::to_owned));
                p.bindable(is_arg, env, out);
            }
            Unary(_, _, _, p) => p.bindable(is_arg, env, out),
            Alternatives(_, _, terms) => {
                for t in terms {
                    t.bindable(is_arg, env, out);
                }
            }
            _ => {}
        }
    }

    /// The term, where the variables `names` are bound.
    fn bind(self, names: &[String]) -> Imp {
        let pair = |parts: Box<[Imp; 2]>| {
            let [a, b] = *parts;
            Box::new([a.bind(names), b.bind(names)])
        };
        match self {
            Var(at, name)
                if name
                    .bindable()
                    .is_some_and(|x| names.iter().any(|n| n == x)) =>
            {
                BindVar(at, name)
            }
            Bind(at, kind, count, info, name, parts) => {
                let bound = name.as_ref().and_then(Nm::bindable);
                let names: Vec<String> = names
                    .iter()
                    .filter(|n| Some(n.as_str()) != bound)
                    .cloned()
                    .collect();
                let [a, b] = *parts;
                let parts = Box::new([a.bind(&names), b.bind(&names)]);
                Bind(at, kind, count, info, name, parts)
            }
            App(at, call, parts) => App(at, call, pair(parts)),
            Named(at, name, parts) => Named(at, name, pair(parts)),
            Imp::As(at, name_at, name, p) => Imp::As(at, name_at, name, Box::new(p.bind(names))),
            Unary(at, ctor, more, p) => Unary(at, ctor, more, Box::new(p.bind(names))),
            Alternatives(at, default, terms) => Alternatives(
                at,
                default.map(|t| Box::new(t.bind(names))),
                terms.into_iter().map(|t| t.bind(names)).collect(),
            ),
            t => t,
        }
    }
}

/// The text of the values, where `module` is the name of the module.
struct Writer<'a> {
    module: &'a str,
    out: String,
}

impl Writer<'_> {
    fn push(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn fc(&mut self, at: Fc) {
        match at.places {
            None => self.push(&format!(" {TT}EmptyFC")),
            Some(((l, c), (m, d))) => {
                let parts: Vec<String> = self.module.rsplit('.').map(string).collect();
                let module = parts.join(", ");
                self.push(&format!(
                    " ({TT}MkFC ({TT}PhysicalIdrSrc ({TT}MkMI [{module}])) ({l}, {c}) ({m}, {d}))"
                ));
            }
        }
    }

    fn list<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.push(" [");
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.push(", ");
            }
            f(self, item);
        }
        self.push("]");
    }

    fn name(&mut self, name: &Nm) {
        self.push(" ");
        name.write(&mut self.out);
    }

    fn open(&mut self, ctor: &str, at: Fc) {
        self.push(&format!(" ({IMP}{ctor}"));
        self.fc(at);
    }

    fn terms(&mut self, terms: &[Imp]) {
        for t in terms {
            self.term(t);
        }
        self.push(")");
    }

    fn term(&mut self, t: &Imp) {
        match t {
            Imp::Unquote(_, i) => self.push(&format!(" {UNQUOTED}{i}")),
            Var(at, name) | BindVar(at, name) => {
                let is_var = matches!(t, Var(..));
                self.open(if is_var { "IVar" } else { "IBindVar" }, *at);
                self.name(name);
                self.push(")");
            }
            Bind(at, kind, count, info, name, parts) => {
                let ctor = match kind {
                    Binding::Pi => "IPi",
                    Binding::Lam => "ILam",
                };
                self.open(ctor, *at);
                self.push(&format!(" {TT}{count}"));
                match info {
                    Info::Explicit => self.push(&format!(" {TT}ExplicitArg")),
                    Info::Implicit => self.push(&format!(" {TT}ImplicitArg")),
                    Info::Auto => self.push(&format!(" {TT}AutoImplicit")),
                    Info::Default(t) => {
                        self.push(&format!(" ({TT}DefImplicit"));
                        self.term(t);
                        self.push(")");
                    }
                }
                match name {
                    None => self.push(" Prelude.Types.Nothing"),
                    Some(name) => {
                        self.push(" (Prelude.Types.Just");
                        self.name(name);
                        self.push(")");
                    }
                }
                self.terms(&**parts);
            }
            Let(at, name_at, count, name, parts) => {
                self.open("ILet", *at);
                self.fc(*name_at);
                self.push(&format!(" {TT}{count}"));
                self.name(name);
                self.terms(&**parts);
            }
            Case(at, parts, clauses) => {
                self.open("ICase", *at);
                self.push(" []");
                self.term(&parts[0]);
                self.term(&parts[1]);
                self.list(clauses, Self::clause);
                self.push(")");
            }
            Local(at, decls, t) => {
                self.open("ILocal", *at);
                self.list(decls, Self::decl);
                self.terms(std::slice::from_ref(t));
            }
            Imp::Update(at, fields, t) => {
                self.open("IUpdate", *at);
                self.list(fields, |w, f| {
                    let ctor = if f.is_function {
                        "ISetFieldApp"
                    } else {
                        "ISetField"
                    };
                    let path: Vec<String> = f.path.iter().map(|s| string(s)).collect();
                    w.push(&format!("{IMP}{ctor} [{}]", path.join(", ")));
                    w.term(&f.value);
                });
                self.terms(std::slice::from_ref(t));
            }
            App(at, call, parts) => {
                let ctor = match call {
                    Call::Plain => "IApp",
                    Call::Auto => "IAutoApp",
                    Call::With => "IWithApp",
                };
                self.open(ctor, *at);
                self.terms(&**parts);
            }
            Named(at, name, parts) => {
                self.open("INamedApp", *at);
                self.term(&parts[0]);
                self.name(name);
                self.terms(&parts[1..]);
            }
            Alternatives(at, default, terms) => {
                self.open("IAlternative", *at);
                match default {
                    None => self.push(&format!(" {IMP}FirstSuccess")),
                    Some(t) => {
                        self.push(&format!(" ({IMP}UniqueDefault"));
                        self.term(t);
                        self.push(")");
                    }
                }
                self.list(terms, Self::term);
                self.push(")");
            }
            Imp::Rewrite(at, parts) => {
                self.open("IRewrite", *at);
                self.terms(&**parts);
            }
            Imp::As(at, name_at, name, p) => {
                self.open("IAs", *at);
                self.fc(*name_at);
                self.push(&format!(" {IMP}UseRight"));
                self.name(name);
                self.terms(std::slice::from_ref(p));
            }
            Unary(at, ctor, more, p) => {
                self.open(ctor, *at);
                self.push(&format!(" {more}"));
                self.terms(std::slice::from_ref(p));
            }
            Leaf(at, ctor, more) => {
                self.open(ctor, *at);
                self.push(&format!(" {more})"));
            }
        }
    }

    fn clause(&mut self, c: &Clause) {
        let ctor = match c.rhs {
            Some(_) => "PatClause",
            None => "ImpossibleClause",
        };
        self.open(ctor, c.at);
        self.term(&c.lhs);
        self.terms(c.rhs.as_slice());
    }

    fn signature(&mut self, s: &Signature) {
        self.open("MkTy", s.at);
        self.push(&format!(" ({TT}MkFCVal"));
        self.fc(s.name_at);
        self.name(&s.name);
        self.push(")");
        self.terms(std::slice::from_ref(&s.ty));
    }

    fn decl(&mut self, d: &Decl) {
        match d {
            Decl::Claim {
                at,
                count,
                visibility,
                options,
                signature,
            } => {
                self.push(&format!("({IMP}IClaim ({TT}MkFCVal"));
                self.fc(*at);
                self.push(&format!(
                    " ({IMP}MkIClaimData {TT}{count} {TT}{visibility} [{}]",
                    options.join(", ")
                ));
                self.signature(signature);
                self.push(")))");
            }
            Decl::Def(at, name, clauses) => {
                self.open("IDef", *at);
                self.name(name);
                self.list(clauses, Self::clause);
                self.push(")");
            }
            Decl::Data {
                at,
                body_at,
                visibility,
                totality,
                name,
                ty,
                constructors,
            } => {
                self.open("IData", *at);
                match visibility {
                    None => self.push(&format!(" {IMP}DefaultedValue")),
                    Some(v) => self.push(&format!(" ({IMP}SpecifiedValue {TT}{v})")),
                }
                match totality {
                    None => self.push(" Prelude.Types.Nothing"),
                    Some(t) => self.push(&format!(" (Prelude.Types.Just {TT}{t})")),
                }
                self.open("MkData", *body_at);
                self.name(name);
                self.push(" (Prelude.Types.Just");
                self.term(ty);
                self.push(") []");
                self.list(constructors, Self::signature);
                self.push("))");
            }
        }
    }
}

/// The start of the variable for the value of an unquoted expression.
const UNQUOTED: &str = "unquoted'";

/// The number of the unquoted expression whose variable is `text`.
pub(super) fn unquoted_name(text: &str) -> Option<usize> {
    text.trim().strip_prefix(UNQUOTED)?.parse().ok()
}

/// The number of the unquoted expression that belongs in the place of the source `text`.
pub(super) fn unquoted_value(text: &str) -> Option<usize> {
    unquoted_name(text.trim().strip_suffix('_')?)
}

/// The source of an expression for the quotation, and the expressions after `~`.
pub(super) struct Quotation {
    pub text: String,
    pub unquoted: Vec<CstNode>,
}

/// A form that cannot be quoted: its rule and its place.
pub(super) struct Refused {
    pub kind: String,
    pub span: Span,
}

impl Refused {
    pub(super) fn of(n: &CstNode) -> Self {
        Self {
            kind: n.kind.clone(),
            span: n.span,
        }
    }
}

/// The value of the quotation `n`, a `SimplerExpr`, in the module `module`. The error is the form
/// that cannot be quoted.
pub(super) fn quotation(
    n: &CstNode,
    module: &str,
    fixities: &FixityMap,
) -> Option<Quoted<Quotation>> {
    let mut q = Quoter {
        fixities,
        unquoted: Vec::new(),
        env: Vec::new(),
        section: None,
    };
    let mut w = Writer {
        module,
        out: String::new(),
    };
    let done = if n.child_rule("QuoteParen").is_some() {
        q.type_expr(n.child_rule("TypeExpr")?).map(|t| w.term(&t))
    } else if n.child_rule("QuoteBrace").is_some() {
        let name = Nm::read(&n.child_rule("Name")?.collect_text());
        w.name(&name);
        Ok(())
    } else if n.child_rule("QuoteBrack").is_some() {
        let decls = n.child_rule("NonEmptyBlock")?.find_all("TopDecl");
        q.decls(&decls).map(|ds| w.list(&ds, Writer::decl))
    } else {
        return None;
    };
    Some(done.map(|()| {
        let lets = (0..q.unquoted.len())
            .map(|i| format!("let {UNQUOTED}{i} : {IMP}TTImp = {UNQUOTED}{i}_ in "));
        Quotation {
            text: lets.collect::<String>() + w.out.trim_start(),
            unquoted: q.unquoted,
        }
    }))
}

struct Quoter<'a> {
    fixities: &'a FixityMap,
    unquoted: Vec<CstNode>,
    /// The variables that the quoted source binds around the current place.
    env: Vec<String>,
    /// The offset of the prefix operator after a parenthesis, and the place of the parentheses.
    section: Option<(usize, Fc)>,
}

type Quoted<T> = Result<T, Refused>;

/// The end of the last token of `n`, without the space after it.
fn end_of(n: &CstNode) -> Option<Place> {
    if n.is_token {
        let text = n.text.trim_end();
        let mut lines = text.rsplit('\n');
        let last = u32::try_from(lines.next()?.chars().count()).ok()?;
        let below = u32::try_from(lines.count()).ok()?;
        let at = place(n.span.start);
        return (!text.is_empty()).then_some(match below {
            0 => (at.0, at.1 + last),
            below => (at.0 + below, last),
        });
    }
    n.children.iter().rev().find_map(end_of)
}

fn place(p: mimoid_lang_common::peghs::Pos) -> Place {
    let from_zero = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).saturating_sub(1);
    (from_zero(p.line), from_zero(p.column))
}

fn start_of(n: &CstNode) -> Option<Place> {
    if n.is_token {
        return (!n.text.trim().is_empty()).then(|| place(n.span.start));
    }
    n.children.iter().find_map(start_of)
}

fn at(n: &CstNode) -> Fc {
    Fc {
        places: start_of(n).zip(end_of(n)),
        is_virtual: false,
    }
}

/// The place of the first or the last token `text` directly below `n`.
fn at_token(n: &CstNode, text: &str) -> Fc {
    let found = n
        .children
        .iter()
        .find(|c| c.is_token && c.text.trim() == text);
    found.map_or_else(|| at(n), at)
}

fn count(n: &CstNode) -> &'static str {
    match n.child_rule("Multiplicity").map(CstNode::collect_text) {
        Some(m) if m.trim() == "0" => "M0",
        Some(m) if m.trim() == "1" => "M1",
        _ => "MW",
    }
}

fn is_underscore(n: &CstNode) -> bool {
    n.collect_text().trim() == "_"
}

/// The name that `n` consists of, if it is one.
fn only_name(n: &CstNode) -> Option<&CstNode> {
    if n.kind == "Name" {
        return Some(n);
    }
    let mut rules = n
        .children
        .iter()
        .filter(|c| !c.collect_text().trim().is_empty());
    match (rules.next(), rules.next()) {
        (Some(c), None) if !c.is_token && c.kind != "BracketedExpr" => only_name(c),
        _ => None,
    }
}

/// The lowercase variable that `n` consists of.
fn variable(n: &CstNode) -> Option<String> {
    let name = Nm::read(&only_name(n)?.collect_text());
    name.bindable().map(str::to_owned)
}

impl Quoter<'_> {
    /// `f` with the variables `names` in scope.
    fn with<T>(&mut self, names: Vec<String>, f: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.env.len();
        self.env.extend(names);
        let result = f(self);
        self.env.truncate(before);
        result
    }

    fn type_expr(&mut self, n: &CstNode) -> Quoted<Imp> {
        if n.kind == "Expr" {
            return self.expr(n);
        }
        if let Some(b) = n.child_rule("Binder") {
            return self.binder(b);
        }
        let e = n.child_rule("Expr").ok_or_else(|| Refused::of(n))?;
        let t = self.expr(e)?;
        let Some(symbol) = n.child_rule("BindSymbol") else {
            return Ok(t);
        };
        let ret = self.type_expr(n.child_rule("TypeExpr").ok_or_else(|| Refused::of(n))?)?;
        let info = arrow(symbol);
        let parts = Box::new([t, ret]);
        Ok(Bind(at(n), Binding::Pi, "MW", info, None, parts))
    }

    fn binder(&mut self, b: &CstNode) -> Quoted<Imp> {
        let form = b
            .children
            .iter()
            .find(|c| !c.is_token)
            .ok_or_else(|| Refused::of(b))?;
        let whole = at(form);
        if form.kind == "Lam" {
            return self.lam(form);
        }
        let body = form.child_rules("TypeExpr").last().copied();
        let body = body.ok_or_else(|| Refused::of(form))?;
        if form.kind == "Forall" {
            let names = form.child_rules("UserName");
            let env = names.iter().map(|x| x.collect_text().trim().to_owned());
            let body = self.with(env.collect(), |q| q.type_expr(body))?;
            return Ok(names.iter().rev().fold(body, |body, x| {
                let parts = Box::new([Imp::implicit(at(x), true), body]);
                let name = Some(Nm::read(&x.collect_text()));
                Bind(at(x), Binding::Pi, "M0", Info::Implicit, name, parts)
            }));
        }
        let info = match form.kind.as_str() {
            "ExplicitPi" => arrow(
                form.child_rule("BindSymbol")
                    .ok_or_else(|| Refused::of(form))?,
            ),
            "ImplicitPi" => Info::Implicit,
            "AutoImplicitPi" => Info::Auto,
            "DefaultImplicitPi" => {
                let e = form
                    .child_rule("SimpleExpr")
                    .ok_or_else(|| Refused::of(form))?;
                Info::Default(Box::new(self.simple(e)?))
            }
            _ => return Err(Refused::of(form)),
        };
        let list = form
            .child_rule("PiBindListName")
            .ok_or_else(|| Refused::of(form))?;
        let ty = self.type_expr(
            list.child_rule("TypeExpr")
                .ok_or_else(|| Refused::of(list))?,
        )?;
        let names: Vec<Option<Nm>> = list
            .child_rules("BinderName")
            .into_iter()
            .map(|x| (!is_underscore(x)).then(|| Nm::read(&x.collect_text())))
            .collect();
        let env = names.iter().flatten().filter_map(Nm::bindable);
        let env = env.map(str::to_owned).collect();
        let body = self.with(env, |q| q.type_expr(body))?;
        Ok(names.into_iter().rev().fold(body, |body, name| {
            let parts = Box::new([ty.clone(), body]);
            Bind(whole, Binding::Pi, count(list), info.clone(), name, parts)
        }))
    }

    fn expr(&mut self, n: &CstNode) -> Quoted<Imp> {
        if let Some(l) = n.child_rule("Let") {
            let block = l
                .child_rule("NonEmptyBlock")
                .ok_or_else(|| Refused::of(l))?;
            let body = l.child_rule("TypeExpr").ok_or_else(|| Refused::of(l))?;
            return self.lets(&block.find_all("LetBlock"), false, &mut |q| {
                q.type_expr(body)
            });
        }
        if let Some(r) = n.child_rule("Rewrite") {
            let rule = self.expr(r.child_rule("Expr").ok_or_else(|| Refused::of(r))?)?;
            let body = self.type_expr(r.child_rule("TypeExpr").ok_or_else(|| Refused::of(r))?)?;
            return Ok(Imp::Rewrite(at(r), Box::new([rule, body])));
        }
        match n.child_rule("OpExpr") {
            Some(oe) => self.op_expr(oe),
            None => Err(Refused::of(n)),
        }
    }

    fn op_expr(&mut self, oe: &CstNode) -> Quoted<Imp> {
        let Some(oeb) = oe.child_rule("OpExprBase") else {
            return Err(Refused::of(oe.children.first().unwrap_or(oe)));
        };
        self.op_expr_base(oeb)
    }

    fn op_expr_base(&mut self, oeb: &CstNode) -> Quoted<Imp> {
        let tree = split_op_expr_base(oeb, self.fixities).ok_or_else(|| Refused::of(oeb))?;
        Ok(self.tree(&tree, at(oeb))?.0)
    }

    /// The term, and the place of its last value. `chain` is the place of the whole chain. As the
    /// parser of Idris 2 nests the operators to the right, the place of an operator is from the
    /// value before it to the end of the chain.
    fn tree(&mut self, tree: &OpTree<'_>, chain: Fc) -> Quoted<(Imp, Fc)> {
        match tree {
            OpTree::Atom(n) => Ok((self.any(n)?, at(n))),
            OpTree::Prefix { op, operand, .. } => {
                let whole = match self.section {
                    Some((offset, whole)) if offset == op.span.start.offset => whole,
                    _ => at(op).to(chain),
                };
                let (x, last) = self.tree(operand, chain)?;
                let name = op.collect_text();
                if name.trim() != "-" {
                    if !self.fixities.prefix.contains_key(name.trim()) {
                        return Err(Refused::of(op));
                    }
                    return Ok((Imp::app(whole, Var(at(op), Nm::read(&name)), x), last));
                }
                if let App(_, _, parts) = &x
                    && let Leaf(_, "IPrimVal", constant) = &parts[1]
                    && let Some(n) = constant.strip_prefix(&format!("({TT}BI "))
                    && !n.starts_with('(')
                {
                    let n = n.trim_end_matches(')');
                    let constant = format!("({TT}BI (-{n}))");
                    return Ok((Imp::literal(whole, "fromInteger", constant), last));
                }
                Ok((Imp::app(whole, Imp::var(at(op), "negate"), x), last))
            }
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let (l, before) = self.tree(lhs, chain)?;
                let (r, last) = self.tree(rhs, chain)?;
                let whole = before.to(chain);
                Ok((binary(whole, at(op_node), op, l, r), last))
            }
        }
    }

    /// The expression that `n`, a rule of the operators or below, is.
    fn any(&mut self, n: &CstNode) -> Quoted<Imp> {
        match n.kind.as_str() {
            "TypeExpr" => self.type_expr(n),
            "Expr" => self.expr(n),
            "OpExpr" => self.op_expr(n),
            "OpExprBase" => self.op_expr_base(n),
            "AppExpr" => self.app_expr(n),
            "SimpleExpr" => self.simple(n),
            _ => Err(Refused::of(n)),
        }
    }

    fn app_expr(&mut self, ae: &CstNode) -> Quoted<Imp> {
        let whole = at(ae);
        if let Some(c) = ae.child_rule("Case") {
            return self.case(c);
        }
        if let Some(d) = ae.child_rule("DoBlock") {
            let block = d.child_rule("Block").ok_or_else(|| Refused::of(d))?;
            if d.child_rule("NsDo").is_some() {
                return Err(Refused::of(d));
            }
            return self.acts(d, &block.find_all("DoAct"));
        }
        if let Some(l) = ae.child_rule("Lam") {
            return self.lam(l);
        }
        if let Some(l) = ae.child_rule("LazyExpr") {
            let e = self.simple(l.child_rule("SimpleExpr").ok_or_else(|| Refused::of(l))?)?;
            let text = l.collect_text();
            let (ctor, more) = match text.trim_start() {
                t if t.starts_with("Lazy") => ("IDelayed", format!("{TT}LLazy")),
                t if t.starts_with("Inf") => ("IDelayed", format!("{TT}LInf")),
                t if t.starts_with("Delay") => ("IDelay", String::new()),
                _ => ("IForce", String::new()),
            };
            return Ok(Unary(whole, ctor, more, Box::new(e)));
        }
        if let Some(i) = ae.child_rule("If") {
            let whole = whole.added();
            let c = self.expr(i.child_rule("Expr").ok_or_else(|| Refused::of(i))?)?;
            let [t, e] = i.child_rules("TypeExpr")[..] else {
                return Err(Refused::of(i));
            };
            let clauses = [("True", t), ("False", e)].map(|(name, e)| {
                Ok(Clause {
                    at: whole,
                    lhs: Imp::var(whole, name),
                    rhs: Some(self.type_expr(e)?),
                })
            });
            let clauses = clauses.into_iter().collect::<Quoted<_>>()?;
            let parts = Box::new([c, Imp::var(whole, "Bool")]);
            return Ok(Case(whole, parts, clauses));
        }
        if let (Some(op), Some(e)) = (ae.child_rule("IOperator"), ae.child_rule("Expr")) {
            let tree = split_prefix(ae, (op, e), self.fixities).ok_or_else(|| Refused::of(ae))?;
            return Ok(self.tree(&tree, whole)?.0);
        }
        let Some(head) = ae.child_rule("SimpleExpr") else {
            return Err(Refused::of(ae.children.first().unwrap_or(ae)));
        };
        let mut args = ae.child_rules("ArgExpr").into_iter().peekable();
        // `{ f := v } r`
        let record = head
            .child_rule("SimplerExpr")
            .and_then(|s| s.child_rule("Record"))
            .filter(|_| head.child_rule("PostfixProj").is_none());
        let mut f = match (record, args.peek().and_then(|a| a.child_rule("SimpleExpr"))) {
            (Some(record), Some(value)) => {
                args.next();
                let fields = self.fields(record)?;
                Imp::Update(whole, fields, Box::new(self.simple(value)?))
            }
            _ => self.simple(head)?,
        };
        for a in args {
            if let Some(e) = a.child_rule("SimpleExpr") {
                f = Imp::app(whole, f, self.simple(e)?);
            } else if let Some(b) = a.child_rule("BraceArgs") {
                if let Some(e) = b.child_rule("TypeExpr") {
                    f = App(whole, Call::Auto, Box::new([f, self.type_expr(e)?]));
                    continue;
                }
                let named = b.child_rules("NamedArg");
                if named.is_empty() || b.child_rule("Underscore").is_some() {
                    return Err(Refused::of(b));
                }
                for x in named {
                    let name = x
                        .child_rule("SimpleNamedArg")
                        .ok_or_else(|| Refused::of(x))?;
                    let nm = Nm::read(&name.collect_text());
                    let value = match x.child_rule("TypeExpr") {
                        Some(e) => self.type_expr(e)?,
                        None => Var(at(name), nm.clone()),
                    };
                    f = Named(whole, nm, Box::new([f, value]));
                }
            } else {
                let e = a.child_rule("Expr").ok_or_else(|| Refused::of(a))?;
                f = App(whole, Call::With, Box::new([f, self.expr(e)?]));
            }
        }
        Ok(f)
    }

    fn fields(&mut self, record: &CstNode) -> Quoted<Vec<Field>> {
        let fields = record.child_rules("FieldUpdate").into_iter().map(|f| {
            let value = self.type_expr(f.child_rule("TypeExpr").ok_or_else(|| Refused::of(f))?)?;
            let mut path = Vec::new();
            for c in &f.children {
                match c.kind.as_str() {
                    "Name" | "PostfixProj" => {
                        path.extend(c.collect_text().trim().split('.').map(str::to_owned));
                    }
                    _ => {}
                }
            }
            path.retain(|p| !p.is_empty());
            Ok(Field {
                path,
                is_function: f.has_token("$="),
                value,
            })
        });
        fields.collect()
    }

    fn simple(&mut self, n: &CstNode) -> Quoted<Imp> {
        let inner = n.child_rule("SimplerExpr").ok_or_else(|| Refused::of(n))?;
        let e = self.simpler(inner)?;
        Ok(n.child_rules("PostfixProj").into_iter().fold(e, |e, p| {
            Imp::app(at(p), Var(at(p), Nm::read(&p.collect_text())), e)
        }))
    }

    fn simpler(&mut self, n: &CstNode) -> Quoted<Imp> {
        let whole = at(n);
        if n.has_token("~")
            && let Some(e) = n.child_rule("SimplerExpr")
        {
            self.unquoted.push(e.clone());
            return Ok(Imp::Unquote(whole, self.unquoted.len() - 1));
        }
        if let Some(a) = n.child_rule("Atom") {
            return self.atom(a);
        }
        if let Some(s) = n.child_rule("StrLit") {
            let text = s.collect_text();
            let text = text.trim();
            let hashes = text.chars().take_while(|c| *c == '#').count();
            let is_plain =
                s.find_first("Interp").is_none() && !text[hashes..].starts_with("\"\"\"");
            let (true, Ok(quote), Some((a, b))) =
                (is_plain, u32::try_from(hashes + 1), whole.places)
            else {
                return Err(Refused::of(s));
            };
            let mut inner = whole;
            if text.len() > 2 * hashes + 2 {
                inner.places = Some(((a.0, a.1 + quote), (b.0, b.1 - quote)));
            }
            let value = Leaf(inner, "IPrimVal", format!("({TT}Str {text})"));
            let from = Imp::var(whole.added(), "fromString");
            return Ok(Imp::app(whole.added(), from, value));
        }
        if let Some(b) = n.child_rule("BracketedExpr") {
            return self.bracketed(n, b);
        }
        if let Some(l) = n.child_rule("ListExpr")
            && n.child_rule("LBrack").is_some()
        {
            return self.list(n, l);
        }
        if let Some(l) = n.child_rule("SnocListExpr") {
            let items = l.child_rules("Expr");
            let marks = marks(l, &["Comma", "RBrack"]);
            let open = n.child_rule("LSnoc").map_or(whole, at);
            if items.is_empty() {
                return Ok(Imp::var(whole, "Lin"));
            }
            let mut out = Imp::var(open, "Lin");
            for (e, mark) in items.into_iter().zip(marks) {
                let e = self.expr(e)?;
                out = Imp::apply(Imp::var(mark, ":<"), vec![out, e]);
            }
            return Ok(out);
        }
        if let Some(r) = n.child_rule("Record") {
            let name = Nm::Made("rec", 0);
            let fields = self.fields(r)?;
            let var = Var(whole.added(), name.clone());
            let update = Imp::Update(whole.added(), fields, Box::new(var));
            let ty = Imp::implicit(whole.added(), true);
            return Ok(Imp::lambda(whole.added(), Some(name), ty, update));
        }
        if let (Some(x), Some(p)) = (n.child_rule("UserName"), n.child_rule("SimpleExpr")) {
            let p = Box::new(self.simple(p)?);
            return Ok(Imp::As(whole, at(x), Nm::read(&x.collect_text()), p));
        }
        if n.child_rule("DotParen").is_some()
            && let Some(e) = n.child_rule("TypeExpr")
        {
            let e = Box::new(self.type_expr(e)?);
            return Ok(Unary(whole, "IMustUnify", format!("{IMP}UserDotted"), e));
        }
        if let Some(e) = n
            .child_rule("Expr")
            .filter(|_| n.child_rule("IdiomOpen").is_some())
        {
            let ns = n.child_rule("IdiomOpen").map(CstNode::collect_text);
            if ns.is_some_and(|ns| ns.trim() != "[|") {
                return Err(Refused::of(n));
            }
            let e = self.expr(e)?;
            return Ok(idiom(whole.added(), e));
        }
        if let Some(l) = n.child_rule("Lam") {
            return self.lam(l);
        }
        Err(Refused::of(n))
    }

    fn atom(&mut self, a: &CstNode) -> Quoted<Imp> {
        let whole = at(a);
        if let Some(name) = a.child_rule("Name") {
            return Ok(Var(whole, Nm::read(&name.collect_text())));
        }
        let text = a.collect_text();
        let text = text.trim();
        if a.child_rule("Constant").is_some() {
            if text.starts_with('\'') {
                return Ok(Imp::literal(whole, "fromChar", format!("({TT}Ch {text})")));
            }
            if text.starts_with(|c: char| c.is_ascii_digit()) {
                let is_radix = ["0x", "0X", "0o", "0O", "0b", "0B"]
                    .iter()
                    .any(|p| text.starts_with(p));
                return Ok(if !is_radix && text.contains(['.', 'e', 'E']) {
                    Imp::literal(whole, "fromDouble", format!("({TT}Db {text})"))
                } else {
                    Imp::literal(whole, "fromInteger", format!("({TT}BI {text})"))
                });
            }
            let ty = format!("({TT}PrT {TT}{text}Type)");
            return Ok(Leaf(whole, "IPrimVal", ty));
        }
        Ok(match text {
            "_" => Imp::implicit(whole, true),
            "?" => Imp::implicit(whole, false),
            "Type" => Leaf(whole, "IType", String::new()),
            "%search" => Leaf(whole, "ISearch", "50".to_owned()),
            hole if hole.starts_with('?') => Leaf(whole, "IHole", string(&hole[1..])),
            _ => return Err(Refused::of(a)),
        })
    }

    fn bracketed(&mut self, n: &CstNode, b: &CstNode) -> Quoted<Imp> {
        let whole = at(n);
        if let Some(d) = b.child_rule("DPairType") {
            return self.dpair_type(d);
        }
        if let Some(op) = b.child_rule("IOperator") {
            return self.section(n, b, op);
        }
        if !b.child_rules("PostfixProj").is_empty() {
            let fields = b.child_rules("PostfixProj");
            let root = Nm::Made("paRoot", 0);
            let body = fields
                .into_iter()
                .fold(Var(whole.added(), root.clone()), |e, p| {
                    Imp::app(at(p), Var(at(p), Nm::read(&p.collect_text())), e)
                });
            let ty = Imp::implicit(whole.added(), true);
            return Ok(Imp::lambda(whole, Some(root), ty, body));
        }
        let Some(first) = b.child_rule("TypeExpr") else {
            if let Some(rest) = b.child_rule("NonEmptyTuple") {
                // `(, e)`
                let empty = Fc {
                    places: start_of(rest).map(|p| (p, p)),
                    is_virtual: false,
                };
                return self.tuple(Err(empty), rest);
            }
            // `()`
            let [unit, value] = ["Unit", "MkUnit"].map(|x| Imp::var(whole, x));
            let default = Some(Box::new(value.clone()));
            return Ok(Alternatives(whole, default, vec![unit, value]));
        };
        if b.has_token("**") {
            return self.dpair(b, whole);
        }
        let Some(rest) = b
            .child_rule("Tuple")
            .and_then(|t| t.child_rule("NonEmptyTuple"))
        else {
            return self.type_expr(first);
        };
        self.tuple(Ok(first), rest)
    }

    /// The tuple of `first`, or of a variable at the place, and the items of `rest`. An item that
    /// is not there is a parameter.
    fn tuple(&mut self, first: Result<&CstNode, Fc>, rest: &CstNode) -> Quoted<Imp> {
        let mut params = Vec::new();
        let mut items = vec![match first {
            Ok(e) => self.type_expr(e)?,
            Err(at) => {
                params.push((at, Nm::Made("__leftTupleSection", 0)));
                Var(at, Nm::Made("__leftTupleSection", 0))
            }
        }];
        let commas = marks(rest, &["Comma"]);
        let mut sections = 0;
        let mut children = rest.children.iter().peekable();
        while let Some(c) = children.next() {
            if c.kind != "Comma" {
                continue;
            }
            items.push(match children.next_if(|e| e.kind == "TypeExpr") {
                Some(e) => self.type_expr(e)?,
                None => {
                    let name = Nm::Made("__infixTupleSection", sections);
                    sections += 1;
                    params.push((at(c), name.clone()));
                    Var(at(c), name)
                }
            });
        }
        let mut out = items.pop().ok_or_else(|| Refused::of(rest))?;
        for (e, comma) in items.into_iter().zip(commas).rev() {
            let [ty, value] = ["Pair", "MkPair"].map(|x| {
                let f = Imp::var(comma, &format!("Builtin.{x}"));
                Imp::apply(f, vec![e.clone(), out.clone()])
            });
            let default = Some(Box::new(value.clone()));
            out = Alternatives(comma, default, vec![ty, value]);
        }
        Ok(params.into_iter().rev().fold(out, |body, (at, name)| {
            let at = at.added();
            Imp::lambda(at, Some(name), Imp::implicit(at, false), body)
        }))
    }

    /// `(op e)` or `(e op)`.
    fn section(&mut self, n: &CstNode, b: &CstNode, op: &CstNode) -> Quoted<Imp> {
        let whole = at(n);
        let text = op.collect_text();
        let text = text.trim().trim_matches('`').trim();
        let op_first = b.children.first().is_some_and(|c| c.kind == "IOperator");
        let e = b.child_rule(if op_first { "Expr" } else { "TypeExpr" });
        let e = e.ok_or_else(|| Refused::of(b))?;
        if op_first && (text == "-" || self.fixities.prefix.contains_key(text)) {
            let tree = split_prefix(b, (op, e), self.fixities).ok_or_else(|| Refused::of(b))?;
            self.section = Some((op.span.start.offset, whole));
            return Ok(self.tree(&tree, at(e))?.0);
        }
        // `(* a + b)` groups as `(x * a) + b`, which is no section of an operand.
        if op_first
            && let Some(oeb) = e.find_first("OpExprBase")
            && oeb.collect_text().trim() == e.collect_text().trim()
            && let Some(OpTree::BinOp { op: inner, .. }) = split_op_expr_base(oeb, self.fixities)
            && tables::op_fixity(self.fixities, &inner).0
                <= tables::op_fixity(self.fixities, text).0
        {
            return Err(Refused::of(b));
        }
        let e = self.type_expr(e)?;
        let arg = Nm::Made("arg", 0);
        let var = Var(whole, arg.clone());
        let (l, r) = if op_first { (var, e) } else { (e, var) };
        let body = binary(whole, at(op), text, l, r);
        Ok(Imp::lambda(
            whole,
            Some(arg),
            Imp::implicit(whole, true),
            body,
        ))
    }

    fn dpair_type(&mut self, d: &CstNode) -> Quoted<Imp> {
        let x = d.child_rule("UserName").ok_or_else(|| Refused::of(d))?;
        let op = at_token(d, "**");
        let types = d.child_rules("TypeExpr");
        let first = types.first().ok_or_else(|| Refused::of(d))?;
        let binder = at(x).to(at(first));
        let ty = self.type_expr(first)?;
        let name = Nm::read(&x.collect_text());
        let env = name.bindable().map(str::to_owned).into_iter().collect();
        let body = self.with(env, |q| match (d.child_rule("NestedDPair"), types.get(1)) {
            (Some(nested), _) => q.nested_dpair(nested, binder),
            (None, Some(e)) => q.type_expr(e),
            _ => Err(Refused::of(d)),
        })?;
        let body = Imp::lambda(binder, Some(name), ty.clone(), body);
        Ok(Imp::apply(Imp::var(op, DPAIR), vec![ty, body]))
    }

    /// The second part of a dependent pair, whose value is one from the start of `from`.
    fn nested_dpair(&mut self, n: &CstNode, from: Fc) -> Quoted<Imp> {
        match n.child_rule("DPairType") {
            Some(d) => self.dpair_type(d),
            None => self.dpair(n, from.to(at(n))),
        }
    }

    /// `a ** b` in the rule `n`, where the first part is no declaration.
    fn dpair(&mut self, n: &CstNode, whole: Fc) -> Quoted<Imp> {
        let mut parts = n
            .children
            .iter()
            .filter(|c| ["TypeExpr", "Expr", "NestedDPair"].contains(&c.kind.as_str()));
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else {
            return Err(Refused::of(n));
        };
        let op = at_token(n, "**");
        let first = self.type_expr(a)?;
        let second = match b.kind.as_str() {
            "NestedDPair" => self.nested_dpair(b, op)?,
            _ => self.expr(b)?,
        };
        let value = Imp::apply(Imp::var(op, MK_DPAIR), vec![first, second.clone()]);
        let Some(x) = only_name(a).map(|x| Nm::read(&x.collect_text())) else {
            return Ok(value);
        };
        if matches!(x, Nm::In(..)) {
            return Ok(value);
        }
        let hole = Imp::implicit(at(a).added(), false);
        let family = Imp::lambda(at(a), Some(x), hole.clone(), second);
        let ty = Imp::apply(Imp::var(op, DPAIR), vec![hole, family]);
        let default = Some(Box::new(value.clone()));
        Ok(Alternatives(whole, default, vec![ty, value]))
    }

    fn list(&mut self, n: &CstNode, l: &CstNode) -> Quoted<Imp> {
        let whole = at(n);
        let items = l.child_rules("Expr");
        if l.has_token("|") {
            let value = self.comprehension(whole, l)?;
            return Ok(value);
        }
        if l.has_token("..") {
            // `Expr` after `..` is the end.
            let dots = l
                .children
                .iter()
                .position(|c| c.is_token && c.text.trim() == "..");
            let last = l.children.iter().rposition(|c| c.kind == "Expr");
            let name = match (last > dots, items.len()) {
                (true, 2) => "rangeFromTo",
                (true, _) => "rangeFromThenTo",
                (false, 1) => "rangeFrom",
                (false, _) => "rangeFromThen",
            };
            let at = whole.added();
            let mut out = Imp::var(at, name);
            for e in items {
                out = Imp::app(at, out, self.expr(e)?);
            }
            return Ok(out);
        }
        if items.is_empty() {
            return Ok(Imp::var(whole, "Nil"));
        }
        let mut starts = vec![n.child_rule("LBrack").map_or(whole, at)];
        starts.extend(marks(l, &["Comma"]));
        let end = marks(l, &["RBrack"]).pop().unwrap_or(whole);
        let items: Vec<Imp> = items
            .into_iter()
            .map(|e| self.expr(e))
            .collect::<Quoted<_>>()?;
        let nil = Imp::var(end, "Nil");
        Ok(items
            .into_iter()
            .zip(starts)
            .rev()
            .fold(nil, |rest, (e, start)| {
                Imp::apply(Imp::var(start, "::"), vec![e, rest])
            }))
    }

    /// `[e | acts]`: the actions, where an expression is a condition, and then `pure e`.
    fn comprehension(&mut self, whole: Fc, l: &CstNode) -> Quoted<Imp> {
        let e = l.child_rule("Expr").ok_or_else(|| Refused::of(l))?;
        let acts = l.child_rules("DoAct");
        self.act_list(&acts, true, &mut |q| {
            let pure = Imp::var(whole, "pure");
            Ok(Imp::app(whole, pure, q.expr(e)?))
        })
    }

    fn lam(&mut self, l: &CstNode) -> Quoted<Imp> {
        if let Some(block) = l.child_rule("NonEmptyBlock") {
            // `\case`
            // The grammar reads `\case` as one token.
            let word = match at(l).places {
                Some((from, _)) => {
                    let token = l.children.iter().find(|c| c.is_token);
                    let to = token.and_then(end_of).unwrap_or(from);
                    Fc {
                        places: Some(((to.0, to.1.saturating_sub(4)), to)),
                        is_virtual: false,
                    }
                }
                None => at(l),
            };
            let name = Nm::Made("lcase", 0);
            let block_at = at(block);
            let clauses = self.alternatives(&block.find_all("CaseAlt"))?;
            let hole = Imp::implicit(block_at.added(), false);
            let parts = Box::new([Var(word, name.clone()), hole]);
            let body = Case(block_at.added(), parts, clauses);
            return Ok(Imp::lambda(
                word.added(),
                Some(name),
                Imp::implicit(word, false),
                body,
            ));
        }
        let list = l.child_rule("BindList").ok_or_else(|| Refused::of(l))?;
        let body = l.child_rule("TypeExpr").ok_or_else(|| Refused::of(l))?;
        self.lambdas(&list.child_rules("BindItem"), body)
    }

    fn lambdas(&mut self, items: &[&CstNode], body: &CstNode) -> Quoted<Imp> {
        let Some((item, rest)) = items.split_first() else {
            return self.type_expr(body);
        };
        let p = item
            .child_rule("SimpleExpr")
            .ok_or_else(|| Refused::of(item))?;
        let p_at = at(p);
        let ty = match item.child_rule("OpExpr") {
            Some(ty) => self.op_expr(ty)?,
            None => Imp::implicit(p_at, false),
        };
        let bind =
            |at, name, parts| Bind(at, Binding::Lam, count(item), Info::Explicit, name, parts);
        if is_underscore(p) {
            let body = self.lambdas(rest, body)?;
            return Ok(bind(p_at, None, Box::new([ty, body])));
        }
        if let Some(x) = variable(p) {
            let body = self.with(vec![x.clone()], |q| q.lambdas(rest, body))?;
            return Ok(bind(p_at, Some(Nm::Basic(x)), Box::new([ty, body])));
        }
        let p = self.simple(p)?;
        let clause = self.clause(p_at, p, &mut |q| q.lambdas(rest, body))?;
        let name = Nm::Made("lamc", 0);
        let parts = Box::new([Var(EMPTY, name.clone()), Imp::implicit(p_at, false)]);
        let case = Case(p_at.added(), parts, vec![clause]);
        Ok(bind(EMPTY, Some(name), Box::new([ty, case])))
    }

    /// The clause of the pattern `lhs`, an argument.
    fn clause(
        &mut self,
        at: Fc,
        lhs: Imp,
        rhs: &mut dyn FnMut(&mut Self) -> Quoted<Imp>,
    ) -> Quoted<Clause> {
        let mut names = Vec::new();
        lhs.bindable(true, &self.env, &mut names);
        let lhs = lhs.bind(&names);
        let rhs = Some(self.with(names, |q| rhs(q))?);
        Ok(Clause { at, lhs, rhs })
    }

    fn alternatives(&mut self, alts: &[&CstNode]) -> Quoted<Vec<Clause>> {
        let mut out = Vec::new();
        for alt in alts {
            let p = self.op_expr(alt.child_rule("OpExpr").ok_or_else(|| Refused::of(alt))?)?;
            let rhs = alt.child_rule("CaseRHS").ok_or_else(|| Refused::of(alt))?;
            out.push(match rhs.child_rule("TypeExpr") {
                Some(e) => self.clause(at(alt), p, &mut |q| q.type_expr(e))?,
                None => {
                    let mut names = Vec::new();
                    p.bindable(true, &self.env, &mut names);
                    Clause {
                        at: at(alt),
                        lhs: p.bind(&names),
                        rhs: None,
                    }
                }
            });
        }
        Ok(out)
    }

    fn case(&mut self, c: &CstNode) -> Quoted<Imp> {
        if c.child_rule("FnDirectOpt").is_some() {
            return Err(Refused::of(c));
        }
        let whole = at(c);
        let e = self.expr(c.child_rule("Expr").ok_or_else(|| Refused::of(c))?)?;
        let block = c.child_rule("Block").ok_or_else(|| Refused::of(c))?;
        let clauses = self.alternatives(&block.find_all("CaseAlt"))?;
        let hole = Imp::implicit(whole.added(), false);
        Ok(Case(whole.added(), Box::new([e, hole]), clauses))
    }

    /// The bindings and declarations `blocks` of a `let` around what `body` gives.
    fn lets(
        &mut self,
        blocks: &[&CstNode],
        is_do: bool,
        body: &mut dyn FnMut(&mut Self) -> Quoted<Imp>,
    ) -> Quoted<Imp> {
        let Some((block, rest)) = blocks.split_first() else {
            return body(self);
        };
        let Some(b) = block.child_rule("LetBinder") else {
            // After a declaration, a binding that can be a clause is one.
            let decls: Vec<CstNode> = blocks
                .iter()
                .map_while(|b| b.child_rule("TopDecl").cloned().or_else(|| clause_of(b)))
                .collect();
            let rest = &blocks[decls.len()..];
            let decls: Vec<&CstNode> = decls.iter().collect();
            let (Some(first), Some(last)) = (decls.first(), decls.last()) else {
                return Err(Refused::of(block));
            };
            let mut whole = at(first).to(at(last));
            whole.is_virtual = !is_do;
            let names = defined(&decls);
            return self.with(names, |q| {
                let decls = q.decls(&decls)?;
                Ok(Local(whole, decls, Box::new(q.lets(rest, is_do, body)?)))
            });
        };
        let mut whole = at(b);
        whole.is_virtual = !is_do;
        let p = b.child_rule("Expr").ok_or_else(|| Refused::of(b))?;
        let types = b.child_rules("TypeExpr");
        let (ty, value) = match types[..] {
            [ty, value] => (self.type_expr(ty)?, value),
            [value] => {
                let mut at = at(p);
                if count(b) != "MW" {
                    at = whole.to(at);
                }
                (Imp::implicit(at, true), value)
            }
            _ => return Err(Refused::of(b)),
        };
        let value = self.type_expr(value)?;
        let alts = b.child_rule("Block").map(|b| b.find_all("CaseAlt"));
        let alts = alts.unwrap_or_default();
        if alts.is_empty()
            && let Some(x) = variable(p)
        {
            let body = self.with(vec![x.clone()], |q| q.lets(rest, is_do, body))?;
            let parts = Box::new([ty, value, body]);
            return Ok(Let(whole, at(p), count(b), Nm::Basic(x), parts));
        }
        let p = self.expr(p)?;
        let mut clauses = vec![self.clause(whole, p, &mut |q| q.lets(rest, is_do, body))?];
        clauses.extend(self.alternatives(&alts)?);
        Ok(Case(whole.added(), Box::new([value, ty]), clauses))
    }

    fn acts(&mut self, block: &CstNode, acts: &[&CstNode]) -> Quoted<Imp> {
        let Some((last, before)) = acts.split_last() else {
            return Err(Refused::of(block));
        };
        let e = last
            .child_rule("Expr")
            .filter(|_| {
                last.children
                    .iter()
                    .all(|c| !c.is_token || c.text.trim().is_empty())
            })
            .filter(|_| last.child_rule("DoBindName").is_none())
            .ok_or_else(|| Refused::of(last))?;
        self.act_list(before, false, &mut |q| q.expr(e))
    }

    fn act_list(
        &mut self,
        acts: &[&CstNode],
        guards: bool,
        last: &mut dyn FnMut(&mut Self) -> Quoted<Imp>,
    ) -> Quoted<Imp> {
        let Some((act, rest)) = acts.split_first() else {
            return last(self);
        };
        let whole = at(act);
        let added = whole.added();
        let call = |f: &str, a, b| {
            let f = Imp::app(added, Imp::var(added, f), a);
            Imp::app(added, f, b)
        };
        if act.has_token("let") {
            let block = act
                .child_rule("NonEmptyBlock")
                .ok_or_else(|| Refused::of(act))?;
            return self.lets(&block.find_all("LetBlock"), true, &mut |q| {
                q.act_list(rest, guards, last)
            });
        }
        let exprs = act.child_rules("Expr");
        if act.has_token("rewrite") {
            let rule = self.expr(exprs.first().ok_or_else(|| Refused::of(act))?)?;
            let rest = self.act_list(rest, guards, last)?;
            return Ok(Imp::Rewrite(whole, Box::new([rule, rest])));
        }
        let ty = match act.child_rule("TypeExpr") {
            Some(ty) => self.type_expr(ty)?,
            None => Imp::implicit(added, false),
        };
        let bind =
            |at, name, parts| Bind(at, Binding::Lam, count(act), Info::Explicit, name, parts);
        if let Some(x) = act.child_rule("DoBindName") {
            let value = self.expr(exprs.first().ok_or_else(|| Refused::of(act))?)?;
            let name = (!is_underscore(x)).then(|| x.collect_text().trim().to_owned());
            let names = name.iter().cloned().collect();
            let body = self.with(names, |q| q.act_list(rest, guards, last))?;
            let name = name.map(Nm::Basic);
            // An action that binds `_` names it so.
            let name = name.or_else(|| Some(Nm::Basic("_".to_owned())));
            return Ok(call(">>=", value, bind(at(x), name, Box::new([ty, body]))));
        }
        match exprs[..] {
            [e] => {
                let mut e = self.expr(e)?;
                if guards {
                    e = Imp::app(whole, Imp::var(whole, "guard"), e);
                }
                Ok(call(">>", e, self.act_list(rest, guards, last)?))
            }
            [p, value] => {
                let p = self.expr(p)?;
                let p_at = p.at().added();
                let value = self.expr(value)?;
                let alts = act.child_rule("Block").map(|b| b.find_all("CaseAlt"));
                let mut names = Vec::new();
                p.bindable(false, &self.env, &mut names);
                let lhs = p.bind(&names);
                let rhs = self.with(names, |q| q.act_list(rest, guards, last))?;
                let mut clauses = vec![Clause {
                    at: whole,
                    lhs,
                    rhs: Some(rhs),
                }];
                clauses.extend(self.alternatives(&alts.unwrap_or_default())?);
                let name = Nm::Made("_", 0);
                let hole = Imp::implicit(added, false);
                let parts = Box::new([Var(p_at, name.clone()), hole]);
                let case = Case(added, parts, clauses);
                let f = Imp::lambda(EMPTY, Some(name), ty, case);
                Ok(call(">>=", value, f))
            }
            _ => Err(Refused::of(act)),
        }
    }

    fn decls(&mut self, decls: &[&CstNode]) -> Quoted<Vec<Decl>> {
        let mut out: Vec<Decl> = Vec::new();
        for d in decls {
            if let Some(c) = d.child_rule("LocalClaim") {
                self.claim(c, &mut out)?;
            } else if let Some(c) = d
                .child_rule("Definition")
                .and_then(|d| d.child_rule("ClauseAt"))
            {
                let (name, clause) = self.definition(c)?;
                match out.last_mut() {
                    Some(Decl::Def(_, last, clauses)) if *last == name => clauses.push(clause),
                    _ => out.push(Decl::Def(clause.at, name, vec![clause])),
                }
            } else if let Some(d) = d.child_rule("DataDecl") {
                out.push(self.data(d)?);
            } else {
                let form = d.children.iter().find(|c| !c.is_token);
                return Err(Refused::of(form.unwrap_or(d)));
            }
        }
        Ok(out)
    }

    /// The type of a declaration, which binds its free variables.
    fn declared(&mut self, ty: &CstNode) -> Quoted<Imp> {
        let ty = self.type_expr(ty)?;
        let mut names = Vec::new();
        ty.bindable(true, &self.env, &mut names);
        Ok(ty.bind(&names))
    }

    fn claim(&mut self, c: &CstNode, out: &mut Vec<Decl>) -> Quoted<()> {
        let mut visibility = "Private";
        let mut options = Vec::new();
        for o in c.child_rules("VisOpt") {
            let text = o.collect_text();
            let words: Vec<&str> = text.split_whitespace().collect();
            match words[..] {
                ["public", "export"] | ["publicexport"] => visibility = "Public",
                ["export"] => visibility = "Export",
                ["private"] => visibility = "Private",
                ["total"] => options.push(format!("{IMP}Totality {TT}Total")),
                ["covering"] => options.push(format!("{IMP}Totality {TT}CoveringOnly")),
                ["partial"] => options.push(format!("{IMP}Totality {TT}PartialOK")),
                ["%inline"] => options.push(format!("{IMP}Inline")),
                ["%noinline"] => options.push(format!("{IMP}NoInline")),
                ["%tcinline"] => options.push(format!("{IMP}TCInline")),
                ["%macro"] => options.push(format!("{IMP}Macro")),
                ["%hint"] => options.push(format!("{IMP}Hint True")),
                _ => return Err(Refused::of(o)),
            }
        }
        let t = c.child_rule("TyDecls").ok_or_else(|| Refused::of(c))?;
        let ty = self.declared(t.child_rule("TypeExpr").ok_or_else(|| Refused::of(t))?)?;
        for x in t.child_rules("Name") {
            out.push(Decl::Claim {
                at: at(c),
                count: count(c),
                visibility,
                options: options.clone(),
                signature: Signature {
                    at: at(t),
                    name_at: at(x),
                    name: Nm::read(&x.collect_text()),
                    ty: ty.clone(),
                },
            });
        }
        Ok(())
    }

    fn definition(&mut self, c: &CstNode) -> Quoted<(Nm, Clause)> {
        let (Some(oe), Some(rhs)) = (c.child_rule("OpExpr"), c.child_rule("ParseRHS")) else {
            return Err(Refused::of(c));
        };
        if rhs.child_rule("WithStart").is_some() {
            return Err(Refused::of(rhs));
        }
        let lhs = extract_clause_lhs_from_ca(c, self.fixities).ok_or_else(|| Refused::of(oe))?;
        if lhs
            .args
            .iter()
            .any(|a| !matches!(a, ClauseArg::Node(_) | ClauseArg::Brace(_)))
        {
            return Err(Refused::of(oe));
        }
        let mut p = self.op_expr(oe)?;
        let mut names = Vec::new();
        p.bindable(false, &self.env, &mut names);
        p = p.bind(&names);
        let whole = at(c);
        let Some(e) = rhs.child_rule("TypeExpr") else {
            let clause = Clause {
                at: whole,
                lhs: p,
                rhs: None,
            };
            return Ok((Nm::read(&lhs.head), clause));
        };
        let block = rhs
            .child_rule("WhereBlock")
            .and_then(|w| w.child_rule("BlockAfter"));
        let decls = block.map(|b| b.find_all("TopDecl")).unwrap_or_default();
        // Idris 2 reads the declarations of a `where` before it binds the names of the clause.
        let local = self.decls(&decls)?;
        let body = self.with(names, |q| q.type_expr(e))?;
        let body = if local.is_empty() {
            body
        } else {
            Local(whole, local, Box::new(body))
        };
        let clause = Clause {
            at: whole,
            lhs: p,
            rhs: Some(body),
        };
        Ok((Nm::read(&lhs.head), clause))
    }

    fn data(&mut self, d: &CstNode) -> Quoted<Decl> {
        let body = d.child_rule("DataDeclBody").ok_or_else(|| Refused::of(d))?;
        let vis = d.child_rule("DataVisOpt");
        let word = |kind| {
            let n = vis.and_then(|v| v.child_rule(kind));
            n.map(|n| n.collect_text().split_whitespace().collect::<String>())
        };
        let visibility = word("VisOption").map(|v| match v.as_str() {
            "publicexport" => "Public",
            "export" => "Export",
            _ => "Private",
        });
        let totality = word("TotalityOpt").map(|t| match t.as_str() {
            "total" => "Total",
            "covering" => "CoveringOnly",
            _ => "PartialOK",
        });
        let x = body
            .child_rule("DataTypeName")
            .ok_or_else(|| Refused::of(body))?;
        let name = Nm::read(&x.collect_text());
        let mut constructors = Vec::new();
        let ty = if let Some(g) = body.child_rule("GadtData") {
            let Some(w) = g.child_rule("DataWhere") else {
                return Err(Refused::of(g));
            };
            if w.child_rule("DataOpts")
                .is_some_and(|o| !o.collect_text().trim().is_empty())
            {
                return Err(Refused::of(w));
            }
            for c in w.find_all("ConDecl") {
                let ty = self.declared(c.child_rule("TypeExpr").ok_or_else(|| Refused::of(c))?)?;
                for x in c.child_rules("DataConstructorName") {
                    constructors.push(Signature {
                        at: at(c),
                        name_at: at(x),
                        name: Nm::read(&x.collect_text()),
                        ty: ty.clone(),
                    });
                }
            }
            self.declared(g.child_rule("TypeExpr").ok_or_else(|| Refused::of(g))?)?
        } else {
            let s = body
                .child_rule("SimpleData")
                .ok_or_else(|| Refused::of(body))?;
            let params = s.child_rules("Name");
            let whole = at(body).to(at_token(s, "="));
            for c in s.child_rules("SimpleCon") {
                let con = c
                    .child_rule("DataConstructorName")
                    .ok_or_else(|| Refused::of(c))?;
                let mut ty = params.iter().fold(Var(at(x), name.clone()), |f, p| {
                    Imp::app(whole, f, Var(at(p), Nm::read(&p.collect_text())))
                });
                for a in c.child_rules("ArgExpr").into_iter().rev() {
                    let e = a.child_rule("SimpleExpr").ok_or_else(|| Refused::of(a))?;
                    let parts = Box::new([self.simple(e)?, ty]);
                    ty = Bind(at(a), Binding::Pi, "MW", Info::Explicit, None, parts);
                }
                let mut names = Vec::new();
                ty.bindable(true, &self.env, &mut names);
                constructors.push(Signature {
                    at: at(c),
                    name_at: at(con),
                    name: Nm::read(&con.collect_text()),
                    ty: ty.bind(&names),
                });
            }
            let universe = Leaf(whole, "IType", String::new());
            params.iter().rev().fold(universe.clone(), |ty, p| {
                let parts = Box::new([universe.clone(), ty]);
                Bind(at(p), Binding::Pi, "MW", Info::Explicit, None, parts)
            })
        };
        Ok(Decl::Data {
            at: at(d),
            body_at: at(body),
            visibility,
            totality,
            name,
            ty,
            constructors,
        })
    }
}

const DPAIR: &str = "Builtin.DPair.DPair";
const MK_DPAIR: &str = "Builtin.DPair.MkDPair";

/// The names that the declarations `decls` define.
fn defined(decls: &[&CstNode]) -> Vec<String> {
    decls
        .iter()
        .filter_map(|d| d.child_rule("LocalClaim")?.child_rule("TyDecls"))
        .flat_map(|t| t.child_rules("Name"))
        .map(|x| x.collect_text().trim().to_owned())
        .collect()
}

/// The declaration `x = e` that the block `b` of a `let` can be.
fn clause_of(b: &CstNode) -> Option<CstNode> {
    let b = b.child_rule("LetBinder")?;
    let types = b.child_rules("TypeExpr");
    let is_plain = types.len() == 1
        && b.has_token("=")
        && b.child_rules("Multiplicity")
            .iter()
            .chain(&b.child_rules("Block"))
            .all(|n| n.collect_text().trim().is_empty());
    if !is_plain {
        return None;
    }
    let rule = |kind: &str, children| CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span: b.span,
        children,
    };
    let rhs = rule("ParseRHS", vec![types[0].clone()]);
    let lhs = b.child_rule("Expr")?.child_rule("OpExpr")?.clone();
    let clause = rule("ClauseAt", vec![lhs, rhs]);
    Some(rule("TopDecl", vec![rule("Definition", vec![clause])]))
}

fn arrow(symbol: &CstNode) -> Info {
    if symbol.collect_text().trim() == "=>" {
        Info::Auto
    } else {
        Info::Explicit
    }
}

/// The places of the rules of `kinds` directly below `n`.
fn marks(n: &CstNode, kinds: &[&str]) -> Vec<Fc> {
    n.children
        .iter()
        .filter(|c| kinds.contains(&c.kind.as_str()))
        .map(at)
        .collect()
}

fn binary(whole: Fc, op_at: Fc, op: &str, l: Imp, r: Imp) -> Imp {
    match op {
        "=" => {
            let terms = ["===", "~=~"].map(|f| {
                Imp::apply(
                    Var(whole, Nm::Basic(f.to_owned())),
                    vec![l.clone(), r.clone()],
                )
            });
            Alternatives(whole, None, terms.into())
        }
        "$" => Imp::app(whole, l, r),
        _ => {
            let name = match op.chars().next() {
                Some(c) if c.is_alphabetic() => Nm::read(op),
                _ => Nm::Basic(op.to_owned()),
            };
            Imp::app(whole, Imp::app(whole, Var(op_at, name), l), r)
        }
    }
}

fn idiom(at: Fc, e: Imp) -> Imp {
    match e {
        App(inner, Call::Plain, parts) => {
            let [f, x] = *parts;
            let f = idiom(inner.added(), f);
            Imp::app(at, Imp::app(at, Imp::var(at, "<*>"), f), x)
        }
        Alternatives(inner, default, terms) => Alternatives(
            inner,
            default.map(|t| Box::new(idiom(inner, *t))),
            terms.into_iter().map(|t| idiom(inner, t)).collect(),
        ),
        e => Imp::app(at, Imp::var(at, "pure"), e),
    }
}
