//! Types, schemes and class predicates of the Haskell 98 type inference (ADR 0049).

use std::collections::BTreeMap;
use std::fmt;

/// A type. `Var` is a unification variable, `Gen` a quantified variable of a scheme.
/// Functions, lists and tuples are applications of the constructors `->`, `[]` and
/// `(,)`, `(,,)`, ...
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ty {
    Var(u32),
    Gen(u32),
    Con(String),
    App(Box<Ty>, Box<Ty>),
}

pub fn tcon(name: &str) -> Ty {
    Ty::Con(name.to_owned())
}

pub fn tapp(f: Ty, a: Ty) -> Ty {
    Ty::App(Box::new(f), Box::new(a))
}

pub fn tapps(head: Ty, args: Vec<Ty>) -> Ty {
    args.into_iter().fold(head, tapp)
}

pub fn fun(a: Ty, b: Ty) -> Ty {
    tapps(tcon("->"), vec![a, b])
}

pub fn funs(args: Vec<Ty>, ret: Ty) -> Ty {
    args.into_iter().rev().fold(ret, |acc, a| fun(a, acc))
}

pub fn list(a: Ty) -> Ty {
    tapp(tcon("[]"), a)
}

pub fn tuple_con(n: usize) -> String {
    format!("({})", ",".repeat(n.saturating_sub(1)))
}

pub fn tuple(ts: Vec<Ty>) -> Ty {
    match ts.len() {
        0 => tcon("()"),
        1 => ts.into_iter().next().unwrap(),
        n => tapps(Ty::Con(tuple_con(n)), ts),
    }
}

pub fn utuple_con(n: usize) -> String {
    format!("_UTuple{n}")
}

pub fn utuple(ts: Vec<Ty>) -> Ty {
    tapps(Ty::Con(utuple_con(ts.len())), ts)
}

pub fn usum_ty_con(k: usize) -> String {
    format!("_USum{k}")
}

pub fn usum(ts: Vec<Ty>) -> Ty {
    tapps(Ty::Con(usum_ty_con(ts.len())), ts)
}

impl Ty {
    /// The head and the arguments of a type application.
    pub fn spine(&self) -> (&Ty, Vec<&Ty>) {
        match self {
            Ty::App(f, a) => {
                let (h, mut args) = f.spine();
                args.push(a);
                (h, args)
            }
            t => (t, Vec::new()),
        }
    }

    pub fn head_con(&self) -> Option<&str> {
        match self.spine().0 {
            Ty::Con(c) => Some(c),
            _ => None,
        }
    }

    /// `a -> b` as `(a, b)`.
    pub fn as_fun(&self) -> Option<(&Ty, &Ty)> {
        match self.spine() {
            (Ty::Con(c), args) if c == "->" && args.len() == 2 => Some((args[0], args[1])),
            _ => None,
        }
    }

    /// The number of arrows at the top of the type.
    pub fn arity(&self) -> usize {
        self.as_fun().map_or(0, |(_, r)| 1 + r.arity())
    }

    pub fn map_gen(&self, f: &dyn Fn(u32) -> Ty) -> Ty {
        match self {
            Ty::Gen(i) => f(*i),
            Ty::App(a, b) => tapp(a.map_gen(f), b.map_gen(f)),
            t => t.clone(),
        }
    }

    pub fn vars(&self, out: &mut Vec<u32>) {
        match self {
            Ty::Var(v) if !out.contains(v) => out.push(*v),
            Ty::App(a, b) => {
                a.vars(out);
                b.vars(out);
            }
            _ => {}
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn go(t: &Ty, prec: u8, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match t.spine() {
                (Ty::Con(c), args) if c == "->" && args.len() == 2 => {
                    if prec > 0 {
                        write!(f, "(")?;
                    }
                    go(args[0], 1, f)?;
                    write!(f, " -> ")?;
                    go(args[1], 0, f)?;
                    if prec > 0 {
                        write!(f, ")")?;
                    }
                    Ok(())
                }
                (Ty::Con(c), args) if c == "[]" && args.len() == 1 => {
                    if *args[0] == tcon("Char") {
                        return write!(f, "String");
                    }
                    write!(f, "[")?;
                    go(args[0], 0, f)?;
                    write!(f, "]")
                }
                (Ty::Con(c), args) if c.starts_with("(,") && args.len() == c.len() - 1 => {
                    write!(f, "(")?;
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        go(a, 0, f)?;
                    }
                    write!(f, ")")
                }
                (h, args) if !args.is_empty() => {
                    if prec > 1 {
                        write!(f, "(")?;
                    }
                    go(h, 2, f)?;
                    for a in args {
                        write!(f, " ")?;
                        go(a, 2, f)?;
                    }
                    if prec > 1 {
                        write!(f, ")")?;
                    }
                    Ok(())
                }
                _ => match t {
                    Ty::Var(v) => write!(f, "t{v}"),
                    Ty::Gen(v) => write!(f, "{}", gen_name(*v)),
                    Ty::Con(c) => write!(f, "{c}"),
                    Ty::App(..) => unreachable!(),
                },
            }
        }
        go(self, 0, f)
    }
}

fn gen_name(i: u32) -> String {
    let letters = "abcdefghijklmnopqrstuvwxyz";
    let c = letters.as_bytes()[(i % 26) as usize] as char;
    if i < 26 {
        c.to_string()
    } else {
        format!("{c}{}", i / 26)
    }
}

/// A class predicate `C t`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pred {
    /// The class, qualified by the declaring module (`Prelude.Eq`, ADR 0180).
    pub class: String,
    pub ty: Ty,
}

/// How messages show a class: only the classes of the Prelude go without their module, so
/// that a message does not depend on which other modules the program has (ADR 0180).
pub(crate) fn class_display(qual: &str) -> &str {
    qual.strip_prefix("Prelude.").unwrap_or(qual)
}

impl fmt::Display for Pred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let class = class_display(&self.class);
        match &self.ty {
            t @ Ty::App(..) => write!(f, "{class} ({t})"),
            t => write!(f, "{class} {t}"),
        }
    }
}

/// `forall Gen(0..ngen). preds => ty`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub ngen: u32,
    pub preds: Vec<Pred>,
    pub ty: Ty,
}

impl Scheme {
    pub fn mono(ty: Ty) -> Self {
        Scheme {
            ngen: 0,
            preds: Vec::new(),
            ty,
        }
    }
}

/// A class: its superclasses and methods. Method schemes quantify the class variable as
/// `Gen(0)` and leave the class predicate out.
#[derive(Clone, Debug)]
pub struct ClassInfo {
    /// The name qualified by `module`.
    pub name: String,
    pub module: String,
    /// The symbol prefix of the declaring module (for default method symbols).
    pub module_sym: String,
    /// Qualified names.
    pub supers: Vec<String>,
    pub methods: Vec<(String, Scheme)>,
    /// Default methods: name and number of argument patterns.
    pub defaults: Vec<(String, usize)>,
}

impl ClassInfo {
    pub fn method_index(&self, m: &str) -> Option<usize> {
        self.methods.iter().position(|(n, _)| n == m)
    }
}

/// An instance `context => C head`. `head` and `context` use `Gen(0..ngen)`.
#[derive(Clone, Debug)]
pub struct InstInfo {
    /// The qualified name of the class.
    pub class: String,
    pub module: String,
    pub ngen: u32,
    pub head: Ty,
    pub context: Vec<Pred>,
    /// The symbol stem of the dictionary and method functions.
    pub sym: String,
    /// Methods the instance defines: name, number of argument patterns, and the reserved
    /// builtin when the definition is just `m = prim'f`.
    pub methods: Vec<(String, usize, Option<String>)>,
    /// Evidence of the superclass predicates at the head, in `ClassInfo::supers` order,
    /// with dictionary parameters `ctx0`, `ctx1`, ... for the context.
    pub supers: Vec<Dict>,
}

/// Evidence for a class predicate: a dictionary.
#[derive(Clone, Debug, PartialEq)]
pub enum Dict {
    /// The dictionary of instance `inst` (index into the program's instances), built from
    /// the dictionaries of its context.
    Inst { inst: usize, args: Vec<Dict> },
    /// A dictionary parameter in scope.
    Param(String),
    /// The superclass dictionary at `index` of the dictionary of class `class`.
    Super {
        dict: Box<Dict>,
        class: String,
        index: usize,
    },
}

/// Fixity of an operator: precedence and associativity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Left,
    Right,
    Non,
}

pub type Fixities = BTreeMap<String, (u8, Assoc)>;

/// The Haskell 2010 Prelude fixities and those of the base library operators.
pub fn standard_fixities() -> Fixities {
    let table: &[(&str, u8, Assoc)] = &[
        ("!!", 9, Assoc::Left),
        (".", 9, Assoc::Right),
        ("!", 9, Assoc::Left),
        ("^", 8, Assoc::Right),
        ("*", 7, Assoc::Left),
        ("*#", 7, Assoc::Left),
        ("/", 7, Assoc::Left),
        ("div", 7, Assoc::Left),
        ("mod", 7, Assoc::Left),
        ("rem", 7, Assoc::Left),
        ("quot", 7, Assoc::Left),
        (".&.", 7, Assoc::Left),
        ("+", 6, Assoc::Left),
        ("+#", 6, Assoc::Left),
        ("-", 6, Assoc::Left),
        ("-#", 6, Assoc::Left),
        ("xor", 6, Assoc::Left),
        ("<>", 6, Assoc::Right),
        (":", 5, Assoc::Right),
        ("++", 5, Assoc::Right),
        (".|.", 5, Assoc::Left),
        ("==", 4, Assoc::Non),
        ("/=", 4, Assoc::Non),
        ("<", 4, Assoc::Non),
        ("<=", 4, Assoc::Non),
        (">", 4, Assoc::Non),
        (">=", 4, Assoc::Non),
        ("elem", 4, Assoc::Non),
        ("notElem", 4, Assoc::Non),
        ("<$>", 4, Assoc::Left),
        ("<$", 4, Assoc::Left),
        ("<*>", 4, Assoc::Left),
        ("*>", 4, Assoc::Left),
        ("<*", 4, Assoc::Left),
        ("&&", 3, Assoc::Right),
        ("||", 2, Assoc::Right),
        (">>", 1, Assoc::Left),
        (">>=", 1, Assoc::Left),
        ("=<<", 1, Assoc::Right),
        ("$", 0, Assoc::Right),
        ("$!", 0, Assoc::Right),
        ("seq", 0, Assoc::Right),
        ("shiftL", 8, Assoc::Left),
        ("shiftR", 8, Assoc::Left),
    ];
    table
        .iter()
        .map(|(o, p, a)| ((*o).to_owned(), (*p, *a)))
        .collect()
}

/// The fixity of `op` (qualifiers dropped); operators without a declaration are
/// `infixl 9`.
pub fn fixity_of(fix: &Fixities, op: &str) -> (u8, Assoc) {
    let base = crate::types::base_of(op);
    fix.get(base).copied().unwrap_or((9, Assoc::Left))
}

/// The unqualified part of `M.N.name` or `M.N.op`.
pub fn base_of(raw: &str) -> &str {
    split_qual(raw).map_or(raw, |(_, b)| b)
}

/// Splits `M.N.name` (or `M.N.op`) into `("M.N", "name")`; `None` for an unqualified name.
pub fn split_qual(raw: &str) -> Option<(&str, &str)> {
    fn qual_end(raw: &str, start: usize) -> usize {
        let rest = &raw[start..];
        let seg = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '\''))
            .unwrap_or(rest.len());
        let is_qual_seg = seg > 0
            && rest.starts_with(|c: char| c.is_ascii_uppercase())
            && rest[seg..].starts_with('.')
            && seg + 1 < rest.len();
        if is_qual_seg {
            qual_end(raw, start + seg + 1)
        } else {
            start
        }
    }
    match qual_end(raw, 0) {
        0 => None,
        end => Some((&raw[..end - 1], &raw[end..])),
    }
}

/// Folds `first (op x)*` by the fixities of the operators. `combine` gets the index of
/// the operator in `ops`.
pub fn fold_by_fixity<E>(
    first: E,
    ops: &[(String, E)],
    fix: &Fixities,
    combine: &mut dyn FnMut(E, usize, E) -> E,
) -> E
where
    E: Clone,
{
    fn go<E: Clone>(
        lhs0: E,
        ops: &[(String, E)],
        min: u8,
        pos: &mut usize,
        fix: &Fixities,
        combine: &mut dyn FnMut(E, usize, E) -> E,
    ) -> E {
        let mut lhs = lhs0;
        while *pos < ops.len() {
            let (prec, assoc) = fixity_of(fix, &ops[*pos].0);
            if prec < min {
                break;
            }
            let i = *pos;
            *pos += 1;
            let next_min = match assoc {
                Assoc::Right => prec,
                _ => prec + 1,
            };
            let rhs = go(ops[i].1.clone(), ops, next_min, pos, fix, combine);
            lhs = combine(lhs, i, rhs);
        }
        lhs
    }
    let mut pos = 0;
    go(first, ops, 0, &mut pos, fix, combine)
}
