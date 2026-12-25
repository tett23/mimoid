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
    /// The type of an argument or a field with `forall` or a context of its own (ADR 0183).
    /// It is never the result of a function type.
    Forall(Box<Quantified>),
    /// The type variable `index` of the `Forall` that is `depth` levels out: `Bound(depth, index)`.
    Bound(u32, u32),
}

/// `forall Bound(0, 0..nvars). preds => ty`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Quantified {
    pub nvars: u32,
    pub preds: Vec<Pred>,
    pub ty: Ty,
}

impl Quantified {
    /// The type and then the arguments of the constraints.
    pub(crate) fn types(&self) -> impl Iterator<Item = &Ty> {
        std::iter::once(&self.ty).chain(self.preds.iter().flat_map(|p| &p.args))
    }

    pub(crate) fn map(&self, f: &dyn Fn(&Ty) -> Ty) -> Ty {
        Ty::Forall(Box::new(Quantified {
            nvars: self.nvars,
            preds: self.preds.iter().map(|p| p.map(f)).collect(),
            ty: f(&self.ty),
        }))
    }

    /// The type and the constraints with `args` for the variables.
    pub(crate) fn at(&self, args: &[Ty]) -> (Ty, Vec<Pred>) {
        fn go(t: &Ty, depth: u32, args: &[Ty]) -> Ty {
            match t {
                Ty::Bound(d, i) if *d == depth => args[*i as usize].clone(),
                Ty::App(a, b) => tapp(go(a, depth, args), go(b, depth, args)),
                Ty::Forall(q) => q.map(&|t| go(t, depth + 1, args)),
                t => t.clone(),
            }
        }
        let preds = self.preds.iter().map(|p| p.map(|t| go(t, 0, args)));
        (go(&self.ty, 0, args), preds.collect())
    }

    /// `forall names. preds => ty`, where the type constructors `names` stand for the variables.
    pub(crate) fn over(names: &[String], preds: &[Pred], ty: &Ty) -> Ty {
        fn go(t: &Ty, depth: u32, names: &[String]) -> Ty {
            match t {
                Ty::Con(c) => match names.iter().position(|n| n == c) {
                    Some(i) => Ty::Bound(depth, i as u32),
                    None => t.clone(),
                },
                Ty::App(a, b) => tapp(go(a, depth, names), go(b, depth, names)),
                Ty::Forall(q) => q.map(&|t| go(t, depth + 1, names)),
                t => t.clone(),
            }
        }
        Ty::Forall(Box::new(Quantified {
            nvars: names.len() as u32,
            preds: preds.iter().map(|p| p.map(|t| go(t, 0, names))).collect(),
            ty: go(ty, 0, names),
        }))
    }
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

    pub(crate) fn has_forall(&self) -> bool {
        match self {
            Ty::App(a, b) => a.has_forall() || b.has_forall(),
            Ty::Forall(_) => true,
            _ => false,
        }
    }

    pub fn map_gen(&self, f: &dyn Fn(u32) -> Ty) -> Ty {
        match self {
            Ty::Gen(i) => f(*i),
            Ty::App(a, b) => tapp(a.map_gen(f), b.map_gen(f)),
            Ty::Forall(q) => q.map(&|t| t.map_gen(f)),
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
            Ty::Forall(q) => q.types().for_each(|t| t.vars(out)),
            _ => {}
        }
    }
}

impl Ty {
    /// The type without the modules of its type constructors.
    pub(crate) fn unqualified(&self) -> Ty {
        match self {
            Ty::Con(c) => Ty::Con(base_of(c).to_owned()),
            Ty::App(f, a) => tapp(f.unqualified(), a.unqualified()),
            Ty::Forall(q) => q.map(&Ty::unqualified),
            Ty::Var(_) | Ty::Gen(_) | Ty::Bound(..) => self.clone(),
        }
    }
}

/// The number of names that `Gen` types in `t` use.
fn gens(t: &Ty) -> u32 {
    match t {
        Ty::Gen(i) => i + 1,
        Ty::App(a, b) => gens(a).max(gens(b)),
        Ty::Forall(q) => q.types().map(gens).max().unwrap_or(0),
        _ => 0,
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// `outer` has the number of the first name of each enclosing `forall`.
        fn go(t: &Ty, prec: u8, outer: &[u32], f: &mut fmt::Formatter<'_>) -> fmt::Result {
            if let Ty::Forall(q) = t {
                let first = outer.last().map_or(0, |n| *n);
                let inner: Vec<u32> =
                    [&outer[..outer.len() - 1], &[first, first + q.nvars]].concat();
                if prec > 0 {
                    write!(f, "(")?;
                }
                if q.nvars > 0 {
                    write!(f, "forall")?;
                    (first..first + q.nvars).try_for_each(|i| write!(f, " {}", gen_name(i)))?;
                    write!(f, ". ")?;
                }
                if let [p] = &q.preds[..] {
                    pred(p, &inner, f)?;
                    write!(f, " => ")?;
                } else if !q.preds.is_empty() {
                    write!(f, "(")?;
                    for (i, p) in q.preds.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        pred(p, &inner, f)?;
                    }
                    write!(f, ") => ")?;
                }
                go(&q.ty, 0, &inner, f)?;
                if prec > 0 {
                    write!(f, ")")?;
                }
                return Ok(());
            }
            match t.spine() {
                (Ty::Con(c), args) if c == "->" && args.len() == 2 => {
                    if prec > 0 {
                        write!(f, "(")?;
                    }
                    go(args[0], 1, outer, f)?;
                    write!(f, " -> ")?;
                    go(args[1], 0, outer, f)?;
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
                    go(args[0], 0, outer, f)?;
                    write!(f, "]")
                }
                (Ty::Con(c), args) if c.starts_with("(,") && args.len() == c.len() - 1 => {
                    write!(f, "(")?;
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        go(a, 0, outer, f)?;
                    }
                    write!(f, ")")
                }
                (h, args) if !args.is_empty() => {
                    if prec > 1 {
                        write!(f, "(")?;
                    }
                    go(h, 2, outer, f)?;
                    for a in args {
                        write!(f, " ")?;
                        go(a, 2, outer, f)?;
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
                    Ty::Bound(d, i) => {
                        let first = outer.len().checked_sub(2 + *d as usize);
                        write!(f, "{}", gen_name(first.map_or(0, |n| outer[n]) + i))
                    }
                    Ty::App(..) | Ty::Forall(_) => unreachable!(),
                },
            }
        }
        fn pred(p: &Pred, outer: &[u32], f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(class_display(&p.class))?;
            p.args.iter().try_for_each(|a| {
                write!(f, " ")?;
                go(a, 2, outer, f)
            })
        }
        // The last number is that of the first name that is free.
        go(self, 0, &[gens(self)], f)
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

/// A class predicate `C t1 t2 ...` (ADR 0221).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pred {
    /// The class, qualified by the declaring module (`Prelude.Eq`, ADR 0180).
    pub class: String,
    pub args: Vec<Ty>,
}

impl Pred {
    /// The predicate of a class with one parameter.
    pub fn new(class: &str, ty: Ty) -> Self {
        Pred {
            class: class.to_owned(),
            args: vec![ty],
        }
    }

    /// The same class at `f` of each type.
    pub fn map(&self, f: impl FnMut(&Ty) -> Ty) -> Self {
        Pred {
            class: self.class.clone(),
            args: self.args.iter().map(f).collect(),
        }
    }
}

/// How messages show a class: only the classes of the Prelude go without their module, so
/// that a message does not depend on which other modules the program has (ADR 0180).
pub(crate) fn class_display(qual: &str) -> &str {
    qual.strip_prefix("Prelude.").unwrap_or(qual)
}

impl fmt::Display for Pred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(class_display(&self.class))?;
        self.args.iter().try_for_each(|a| match a {
            t @ Ty::App(..) => write!(f, " ({t})"),
            t => write!(f, " {t}"),
        })
    }
}

/// `forall Gen(0..ngen). preds => ty`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub ngen: u32,
    pub preds: Vec<Pred>,
    /// The `t1 ~ t2` constraints of the signature.
    pub equalities: Vec<(Ty, Ty)>,
    pub ty: Ty,
}

impl Scheme {
    pub fn mono(ty: Ty) -> Self {
        Scheme {
            ngen: 0,
            preds: Vec::new(),
            equalities: Vec::new(),
            ty,
        }
    }
}

/// `lhs -> rhs`, as indices of the class parameters (ADR 0210).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunDep {
    pub lhs: Vec<u32>,
    pub rhs: Vec<u32>,
}

/// A class: its superclasses and methods. `supers` and the method schemes quantify the class
/// variables as `Gen(0..params)`; the schemes leave the class predicate out.
#[derive(Clone, Debug)]
pub struct ClassInfo {
    /// The name qualified by `module`.
    pub name: String,
    pub module: String,
    /// The symbol prefix of the declaring module (for default method symbols).
    pub module_sym: String,
    /// The number of type parameters.
    pub params: u32,
    /// The names of the type parameters, for messages.
    pub param_names: Vec<String>,
    pub fundeps: Vec<FunDep>,
    pub supers: Vec<Pred>,
    /// The `t1 ~ t2` constraints of the declaration.
    pub equalities: Vec<(Ty, Ty)>,
    pub methods: Vec<(String, Scheme)>,
    pub defaults: Vec<ClassDefault>,
    /// Methods without a default that every instance must define (`MIMOID_REQUIRED`).
    pub required: Vec<String>,
}

/// The default of a method.
#[derive(Clone, Debug)]
pub struct ClassDefault {
    pub method: String,
    /// The number of argument patterns.
    pub arity: usize,
    /// The type of `default m :: ...` (ADR 0210). The class parameters are `Gen(0..params)`.
    /// The class itself is not in its `preds`.
    pub signature: Option<Scheme>,
}

impl ClassInfo {
    pub fn method_index(&self, m: &str) -> Option<usize> {
        self.methods.iter().position(|(n, _)| n == m)
    }

    pub fn default_of(&self, m: &str) -> Option<&ClassDefault> {
        self.defaults.iter().find(|d| d.method == m)
    }
}

/// The pragma of an instance that says how it overlaps with others (ADR 0221).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlap {
    #[default]
    None,
    Overlappable,
    Overlapping,
    Overlaps,
    Incoherent,
}

impl Overlap {
    /// The pragma `word`, in any case.
    pub fn from_pragma(word: &str) -> Option<Self> {
        Some(match word.to_ascii_uppercase().as_str() {
            "OVERLAPPABLE" => Overlap::Overlappable,
            "OVERLAPPING" => Overlap::Overlapping,
            "OVERLAPS" => Overlap::Overlaps,
            "INCOHERENT" => Overlap::Incoherent,
            _ => return None,
        })
    }

    /// Whether a more specific instance may take the place of this one.
    pub(crate) fn may_be_overlapped(self) -> bool {
        matches!(
            self,
            Overlap::Overlappable | Overlap::Overlaps | Overlap::Incoherent
        )
    }

    /// Whether this instance may take the place of a less specific one.
    pub(crate) fn may_overlap(self) -> bool {
        matches!(
            self,
            Overlap::Overlapping | Overlap::Overlaps | Overlap::Incoherent
        )
    }
}

/// An instance `context => C head1 head2 ...`. `heads` and `context` use `Gen(0..ngen)`.
#[derive(Clone, Debug)]
pub struct InstInfo {
    /// The qualified name of the class.
    pub class: String,
    pub module: String,
    pub ngen: u32,
    pub heads: Vec<Ty>,
    pub context: Vec<Pred>,
    /// The `t1 ~ t2` constraints of the declaration.
    pub equalities: Vec<(Ty, Ty)>,
    pub overlap: Overlap,
    /// The symbol stem of the dictionary and method functions.
    pub sym: String,
    /// Methods the instance defines: name, number of argument patterns, and the reserved
    /// builtin when the definition is just `m = prim'f`.
    pub methods: Vec<(String, usize, Option<String>)>,
    /// Evidence of the superclass predicates at the head, in `ClassInfo::supers` order,
    /// with dictionary parameters `ctx0`, `ctx1`, ... for the context.
    pub supers: Vec<Dict>,
    /// For each method from a default with a signature, the dictionaries of the context of the
    /// signature. The parameters are `_ctx0`, ... for the context of the instance, `_mctx0`, ...
    /// for that of the method, and `OWN_DICT` for the instance itself.
    pub default_dicts: BTreeMap<String, Vec<Dict>>,
    /// Where the methods come from, if the instance is derived through a newtype. Then `methods`
    /// is empty.
    pub via: Option<ViaNewtype>,
}

/// The instance of the type inside a newtype, whose methods the newtype has too (ADR 0221).
#[derive(Clone, Debug)]
pub struct ViaNewtype {
    /// The arguments of the class, with the type inside for the newtype.
    pub heads: Vec<Ty>,
    /// Its dictionary, with the parameters of `InstInfo::supers`.
    pub dict: Dict,
}

/// `family args = result`, from `type instance` or an associated type. The types use
/// `Gen(0..ngen)` (ADR 0221).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellFamilyInstance {
    pub family: String,
    pub ngen: u32,
    pub args: Vec<Ty>,
    pub result: Ty,
}

/// The parameter for the dictionary of an instance in its `default_dicts`.
pub const OWN_DICT: &str = "_own";

impl InstInfo {
    /// The type constructor of the head of an instance of a class with one parameter.
    pub fn head_con(&self) -> Option<&str> {
        match self.heads.as_slice() {
            [head] => head.head_con(),
            _ => None,
        }
    }
}

/// Evidence for a class predicate: a dictionary.
#[derive(Clone, Debug, PartialEq)]
pub enum Dict {
    /// The dictionary of instance `inst` (index into the program's instances), built from
    /// the dictionaries of its context.
    Inst { inst: usize, args: Vec<Dict> },
    /// A dictionary parameter in scope, or the dictionary of an enclosing `Rec`.
    Param(String),
    /// A dictionary that refers to itself as `Param(name)` (ADR 0221).
    Rec { name: String, dict: Box<Dict> },
    /// The superclass dictionary at `index` of the dictionary of class `class`.
    Super {
        dict: Box<Dict>,
        class: String,
        index: usize,
    },
    /// The dictionary of `GHC.TypeLits.KnownSymbol` for a string in a type (ADR 0183).
    Symbol(Vec<u32>),
    /// The dictionary of `GHC.TypeLits.KnownNat` for a number in a type, in decimal (ADR 0253).
    Natural(String),
}

impl Dict {
    /// The parameters that this uses. The dictionary of an enclosing `Rec` is not one.
    pub(crate) fn params(&self) -> Vec<&str> {
        match self {
            Dict::Inst { args, .. } => args.iter().flat_map(Dict::params).collect(),
            Dict::Param(n) => vec![n],
            Dict::Rec { name, dict } => {
                let mut inner = dict.params();
                inner.retain(|n| n != name);
                inner
            }
            Dict::Super { dict, .. } => dict.params(),
            Dict::Symbol(_) | Dict::Natural(_) => Vec::new(),
        }
    }

    /// Whether no part of this is a parameter other than the names in `bound`.
    pub(crate) fn is_closed<'a>(&'a self, bound: &mut Vec<&'a str>) -> bool {
        match self {
            Dict::Inst { args, .. } => args.iter().all(|a| a.is_closed(bound)),
            Dict::Param(n) => bound.contains(&n.as_str()),
            Dict::Rec { name, dict } => {
                bound.push(name);
                let closed = dict.is_closed(bound);
                bound.pop();
                closed
            }
            Dict::Super { dict, .. } => dict.is_closed(bound),
            Dict::Symbol(_) | Dict::Natural(_) => true,
        }
    }
}

/// The associativity of an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Left,
    Right,
    Non,
}

/// The precedence and the associativity of an operator.
pub type Fixity = (u8, Assoc);

/// The definition that an operator resolves to (ADR 0197).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FixityKey {
    /// The defining module and the unqualified name.
    Global(String, String),
    /// A local binding, by the number of the binding.
    Local(u32),
}

pub type Fixities = BTreeMap<FixityKey, Fixity>;

/// The fixity of the definition `key`; one without a declaration is `infixl 9`.
pub fn fixity_of(fix: &Fixities, key: &FixityKey) -> Fixity {
    fix.get(key).copied().unwrap_or((9, Assoc::Left))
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

/// An operator expression grouped by fixity (ADR 0233). Numbers are the positions of the terms
/// and of the operators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpTree {
    Term(usize),
    /// Prefix negation. The number is the term right after the `-`.
    Neg(usize, Box<OpTree>),
    Op(Box<OpTree>, usize, Box<OpTree>),
}

/// The fixity of an operator, and the name for the error messages.
#[derive(Clone, Debug)]
pub struct OpFixity {
    pub name: String,
    pub prec: u8,
    pub assoc: Assoc,
}

/// The precedence of prefix negation, whatever `-` is bound to (Haskell 2010, section 10.6).
const NEG_PREC: u8 = 6;

/// Groups `[-] t0 op0 [-] t1 …` as section 10.6 of Haskell 2010 does. `neg[i]` tells whether a
/// `-` precedes term `i`. Two operators without negation never conflict.
pub fn resolve_ops(neg: &[bool], ops: &[OpFixity]) -> Result<OpTree, String> {
    if neg.len() != ops.len() + 1 {
        return Err("empty expression".to_owned());
    }
    Resolver { neg, ops, pos: 0 }.operand(None, 0)
}

/// Checks the section `(e op)` (`left`) or `(op e)`, where `tree` is `e` with the operators
/// `ops`. As in GHC, the associativity of `op` does not matter, and an `e` without prefix
/// negation is not checked.
pub fn check_section(
    tree: &OpTree,
    ops: &[OpFixity],
    op: &OpFixity,
    left: bool,
) -> Result<(), String> {
    let (outer, assoc) = match tree {
        OpTree::Term(_) => return Ok(()),
        OpTree::Neg(..) => (NEG_PREC, Assoc::Left),
        OpTree::Op(_, i, _) => (ops[*i].prec, ops[*i].assoc),
    };
    let side = if left { Assoc::Left } else { Assoc::Right };
    if !has_negation(tree) || op.prec < outer || (op.prec == outer && assoc == side) {
        return Ok(());
    }
    Err(mixed_negation(op))
}

/// Joins `terms`, none of which has a prefix negation, by the fixities of `ops`. `combine` gets
/// the index of the operator in `ops`.
pub fn fold_ops<T>(
    terms: Vec<T>,
    ops: &[OpFixity],
    combine: &mut dyn FnMut(T, usize, T) -> Result<T, String>,
) -> Result<T, String> {
    fn go<T>(
        tree: &OpTree,
        terms: &mut std::vec::IntoIter<T>,
        combine: &mut dyn FnMut(T, usize, T) -> Result<T, String>,
    ) -> Result<T, String> {
        match tree {
            // The terms of a tree are in the order of the source.
            OpTree::Term(_) => terms.next().ok_or_else(|| "internal: no term".to_owned()),
            OpTree::Neg(_, inner) => go(inner, terms, combine),
            OpTree::Op(l, i, r) => {
                let l = go(l, terms, combine)?;
                let r = go(r, terms, combine)?;
                combine(l, *i, r)
            }
        }
    }
    let tree = resolve_ops(&vec![false; terms.len()], ops)?;
    go(&tree, &mut terms.into_iter(), combine)
}

fn has_negation(tree: &OpTree) -> bool {
    match tree {
        OpTree::Term(_) => false,
        OpTree::Neg(..) => true,
        OpTree::Op(l, _, r) => has_negation(l) || has_negation(r),
    }
}

fn mixed_negation(op: &OpFixity) -> String {
    format!(
        "cannot mix prefix negation and '{}' without parentheses",
        op.name
    )
}

struct Resolver<'a> {
    neg: &'a [bool],
    ops: &'a [OpFixity],
    /// The number of operators read so far, which is also the number of the next term.
    pos: usize,
}

impl Resolver<'_> {
    /// The operand after the operator `prev`, with the operators that bind at `min` or tighter.
    fn operand(&mut self, prev: Option<usize>, min: u8) -> Result<OpTree, String> {
        let term = self.pos;
        let lhs = OpTree::Term(term);
        if !self.neg[term] {
            return self.operators(lhs, min);
        }
        if let Some(op) = prev.map(|i| &self.ops[i])
            && op.prec >= NEG_PREC
        {
            return Err(mixed_negation(op));
        }
        let negated = self.operators(lhs, NEG_PREC + 1)?;
        if let Some(op) = self.ops.get(self.pos)
            && op.prec == NEG_PREC
            && op.assoc != Assoc::Left
        {
            return Err(mixed_negation(op));
        }
        self.operators(OpTree::Neg(term, Box::new(negated)), min)
    }

    /// Extends `lhs` with the operators that bind at `min` or tighter.
    fn operators(&mut self, mut lhs: OpTree, min: u8) -> Result<OpTree, String> {
        while let Some(op) = self.ops.get(self.pos)
            && op.prec >= min
        {
            let i = self.pos;
            self.pos += 1;
            let min = match op.assoc {
                Assoc::Right => op.prec,
                Assoc::Left | Assoc::Non => op.prec + 1,
            };
            let rhs = self.operand(Some(i), min)?;
            lhs = OpTree::Op(Box::new(lhs), i, Box::new(rhs));
        }
        Ok(lhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `l6` is a left-associative operator of precedence 6, `r` a right-associative one and `n`
    /// one without associativity.
    fn op(name: &str) -> OpFixity {
        let assoc = match &name[..1] {
            "l" => Assoc::Left,
            "r" => Assoc::Right,
            _ => Assoc::Non,
        };
        OpFixity {
            name: name.to_owned(),
            prec: name[1..].parse().expect("a precedence"),
            assoc,
        }
    }

    fn is_op(word: &str) -> bool {
        word.len() == 2
    }

    fn show(tree: &OpTree, terms: &[&str], ops: &[OpFixity]) -> String {
        match tree {
            OpTree::Term(i) => terms[*i].to_owned(),
            OpTree::Neg(_, inner) => format!("-({})", show(inner, terms, ops)),
            OpTree::Op(l, i, r) => {
                let (l, r) = (show(l, terms, ops), show(r, terms, ops));
                format!("({l} {} {r})", ops[*i].name)
            }
        }
    }

    /// Groups `- a l6 b`, or a section with its missing operand `c`.
    fn group(expr: &str) -> Result<String, String> {
        let mut words: Vec<&str> = expr.split(' ').collect();
        let mut section = None;
        if words[0] == "(" {
            words = words[1..words.len() - 1].to_vec();
            let left = !is_op(words[0]);
            let name = words.remove(if left { words.len() - 1 } else { 0 });
            section = Some((op(name), left));
        }
        let ops: Vec<OpFixity> = words
            .iter()
            .filter(|w| is_op(w))
            .map(|name| op(name))
            .collect();
        let mut neg = Vec::new();
        let mut terms = Vec::new();
        for (i, word) in words.iter().enumerate() {
            if *word != "-" && !is_op(word) {
                neg.push(i > 0 && words[i - 1] == "-");
                terms.push(*word);
            }
        }
        let tree = resolve_ops(&neg, &ops)?;
        let shown = show(&tree, &terms, &ops);
        let Some((op, left)) = section else {
            return Ok(shown);
        };
        check_section(&tree, &ops, &op, left)?;
        Ok(if left {
            format!("({shown} {} c)", op.name)
        } else {
            format!("(c {} {shown})", op.name)
        })
    }

    /// Every pair of an operator of precedence 5, 6 or 7 and each associativity, with a `-` in
    /// each place. GHC 9.10.3 gave the groupings, except those without a `-` that it rejects,
    /// which are what they were before ADR 0233. The table has no expression with a `-` that
    /// GHC rejects for two binary operators.
    #[test]
    fn adr0233_i1_groupings_match_ghc() {
        let table = include_str!("../tests/fixtures/adr0233/grouping.txt");
        let mut wrong = Vec::new();
        for line in table.lines() {
            let (expr, expected) = line.split_once(" | ").expect("a row");
            let got = group(expr).unwrap_or_else(|e| {
                assert!(
                    e.starts_with("cannot mix prefix negation and '"),
                    "{expr}: {e}"
                );
                "error".to_owned()
            });
            if got != expected {
                wrong.push(format!("{expr}: {got}, not {expected}"));
            }
        }
        assert_eq!(table.lines().count(), 419);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
