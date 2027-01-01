//! The declarations that `leanexport` writes (format 3.1.0), and what this crate checks on them.
//!
//! `con-leche` checks that the declarations are right. This module checks that they are about the
//! right statement: what Lean shows on the screen can come from a macro, and these cannot.

use crate::json::Json;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

/// The version of the format that this reads.
pub(crate) const FORMAT: &str = "3.1.0";

type Id = u32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Name {
    Anonymous,
    Str(Id, String),
    Num(Id, i64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Level {
    Zero,
    Succ(Id),
    Max(Id, Id),
    IMax(Id, Id),
    Param(Id),
}

/// The names of variables are in the terms as well: the two files must not differ at all.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Expr {
    Bvar(i64),
    Sort(Id),
    Const(Id, Vec<Id>),
    App(Id, Id),
    Lam(Id, String, Id, Id),
    Forall(Id, String, Id, Id),
    Let(Id, bool, Id, Id, Id),
    Proj(Id, i64, Id),
    Nat(String),
    Str(String),
}

/// The values seen so far, each once, so that equal values have equal numbers.
struct Table<T> {
    ids: HashMap<Rc<T>, Id>,
    items: Vec<Rc<T>>,
}

impl<T: Hash + Eq> Table<T> {
    fn new() -> Self {
        Self {
            ids: HashMap::new(),
            items: Vec::new(),
        }
    }

    fn id(&mut self, item: T) -> Id {
        if let Some(&id) = self.ids.get(&item) {
            return id;
        }
        let id = Id::try_from(self.items.len()).expect("fewer than 2^32 terms");
        let item = Rc::new(item);
        self.items.push(Rc::clone(&item));
        self.ids.insert(item, id);
        id
    }

    fn get(&self, id: Id) -> &T {
        &self.items[id as usize]
    }
}

/// The names, levels, and terms of all files. The numbers in a file are only for that file.
pub(crate) struct Terms {
    names: Table<Name>,
    levels: Table<Level>,
    exprs: Table<Expr>,
}

/// A record of a declaration, with [`Terms`] numbers in place of the ones of the file.
#[derive(Debug, PartialEq, Eq)]
enum Field {
    Plain(Json),
    Name(Id),
    Expr(Id),
    List(Vec<Field>),
    Obj(Vec<(String, Field)>),
}

impl Field {
    fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn expr(&self, key: &str) -> Option<Id> {
        match self.get(key) {
            Some(Self::Expr(e)) => Some(*e),
            _ => None,
        }
    }

    fn each_expr(&self, f: &mut dyn FnMut(Id)) {
        match self {
            Self::Expr(e) => f(*e),
            Self::List(items) => items.iter().for_each(|i| i.each_expr(f)),
            Self::Obj(fields) => fields.iter().for_each(|(_, v)| v.each_expr(f)),
            Self::Plain(_) | Self::Name(_) => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Decl {
    /// `axiom`, `def`, `thm`, `opaque`, `quot`, or `inductive`.
    kind: String,
    record: Field,
}

/// The declarations of one file.
pub(crate) struct Export {
    decls: Vec<Decl>,
    /// The place in `decls` of each name. The names of an inductive type have the same place.
    by_name: HashMap<Id, usize>,
}

/// The form of a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Total,
    Partial,
}

/// The numbers of one file to the numbers of [`Terms`].
#[derive(Default)]
struct Maps {
    names: HashMap<i64, Id>,
    levels: HashMap<i64, Id>,
    exprs: HashMap<i64, Id>,
}

impl Maps {
    fn name(&self, v: &Json) -> Option<Id> {
        self.names.get(&v.num()?).copied()
    }

    fn level(&self, v: &Json) -> Option<Id> {
        self.levels.get(&v.num()?).copied()
    }

    fn expr(&self, v: &Json) -> Option<Id> {
        self.exprs.get(&v.num()?).copied()
    }

    /// `value` of the field `key` of a declaration.
    fn field(&self, key: &str, value: &Json) -> Option<Field> {
        Some(match value {
            Json::Obj(fields) => Field::Obj(
                fields
                    .iter()
                    .map(|(k, v)| Some((k.clone(), self.field(k, v)?)))
                    .collect::<Option<_>>()?,
            ),
            Json::List(items) => Field::List(
                items
                    .iter()
                    .map(|v| self.field(key, v))
                    .collect::<Option<_>>()?,
            ),
            Json::Num(_) => match key {
                "name" | "all" | "ctor" | "ctors" | "induct" | "levelParams" => {
                    Field::Name(self.name(value)?)
                }
                "type" | "value" | "rhs" => Field::Expr(self.expr(value)?),
                "cidx" | "nfields" | "numFields" | "numIndices" | "numMinors" | "numMotives"
                | "numNested" | "numParams" | "regular" => Field::Plain(value.clone()),
                _ => return None,
            },
            plain => Field::Plain(plain.clone()),
        })
    }
}

impl Terms {
    pub(crate) fn new() -> Self {
        let mut names = Table::new();
        names.id(Name::Anonymous);
        let mut levels = Table::new();
        levels.id(Level::Zero);
        Self {
            names,
            levels,
            exprs: Table::new(),
        }
    }

    /// The number of the name with the parts `parts`.
    pub(crate) fn name(&mut self, parts: &[&str]) -> Id {
        (parts.iter()).fold(0, |pre, p| self.names.id(Name::Str(pre, (*p).to_owned())))
    }

    fn text(&self, name: Id) -> String {
        let (pre, last) = match self.names.get(name) {
            Name::Anonymous => return String::new(),
            Name::Str(pre, s) => (*pre, s.clone()),
            Name::Num(pre, n) => (*pre, n.to_string()),
        };
        match self.text(pre) {
            p if p.is_empty() => last,
            p => format!("{p}.{last}"),
        }
    }

    /// Reads a file of `leanexport` that `commit` of Lean wrote.
    pub(crate) fn read(&mut self, text: &str, commit: &str) -> Result<Export, String> {
        let mut maps = Maps::default();
        maps.names.insert(0, 0);
        maps.levels.insert(0, 0);
        let mut out = Export {
            decls: Vec::new(),
            by_name: HashMap::new(),
        };
        let mut lines = text.lines().enumerate();
        let meta = lines.next().and_then(|(_, l)| Json::parse(l));
        let version = |path: &[&str]| {
            (path.iter())
                .try_fold(meta.as_ref()?.get("meta")?, |v, k| v.get(k))
                .and_then(Json::str)
        };
        if version(&["format", "version"]) != Some(FORMAT)
            || version(&["lean", "githash"]) != Some(commit)
        {
            return Err("leanexport has another version than Lean v4.36.0".to_owned());
        }
        for (n, line) in lines {
            Json::parse(line)
                .and_then(|record| self.record(&record, &mut maps, &mut out))
                .ok_or_else(|| format!("line {} of leanexport is not known", n + 1))?;
        }
        Ok(out)
    }

    fn record(&mut self, record: &Json, maps: &mut Maps, out: &mut Export) -> Option<()> {
        let Json::Obj(fields) = record else {
            return None;
        };
        let new = |map: &mut HashMap<i64, Id>, key: &str, id: Id| {
            map.insert(record.get(key)?.num()?, id)
                .is_none()
                .then_some(())
        };
        match &fields[..] {
            [_, _] if record.get("in").is_some() => {
                let id = if let Some(s) = record.get("str") {
                    Name::Str(maps.name(s.get("pre")?)?, s.get("str")?.str()?.to_owned())
                } else {
                    let n = record.get("num")?;
                    Name::Num(maps.name(n.get("pre")?)?, n.get("i")?.num()?)
                };
                new(&mut maps.names, "in", self.names.id(id))
            }
            [_, _] if record.get("il").is_some() => {
                let two = |v: &Json| match v {
                    Json::List(l) => match &l[..] {
                        [a, b] => Some((maps.level(a)?, maps.level(b)?)),
                        _ => None,
                    },
                    _ => None,
                };
                let level = if let Some(l) = record.get("succ") {
                    Level::Succ(maps.level(l)?)
                } else if let Some(n) = record.get("param") {
                    Level::Param(maps.name(n)?)
                } else if let Some(l) = record.get("max") {
                    let (a, b) = two(l)?;
                    Level::Max(a, b)
                } else {
                    let (a, b) = two(record.get("imax")?)?;
                    Level::IMax(a, b)
                };
                new(&mut maps.levels, "il", self.levels.id(level))
            }
            [_, _] if record.get("ie").is_some() => {
                let (kind, v) = fields.iter().find(|(k, _)| k != "ie")?;
                let expr = Self::expr(kind, v, maps)?;
                new(&mut maps.exprs, "ie", self.exprs.id(expr))
            }
            [(kind, v)]
                if ["axiom", "def", "thm", "opaque", "quot", "inductive"]
                    .contains(&kind.as_str()) =>
            {
                let decl = Decl {
                    kind: kind.clone(),
                    record: maps.field(kind, v)?,
                };
                let names = match kind.as_str() {
                    "inductive" => ["types", "ctors", "recs"]
                        .iter()
                        .map(|k| match decl.record.get(k)? {
                            Field::List(l) => Some(l.iter().map(|d| d.get("name"))),
                            _ => None,
                        })
                        .collect::<Option<Vec<_>>>()?
                        .into_iter()
                        .flatten()
                        .collect(),
                    _ => vec![decl.record.get("name")],
                };
                for n in names {
                    let Some(Field::Name(n)) = n else {
                        return None;
                    };
                    // A second declaration with the same name could hide the first one.
                    if out.by_name.insert(*n, out.decls.len()).is_some() {
                        return None;
                    }
                }
                out.decls.push(decl);
                Some(())
            }
            _ => None,
        }
    }

    fn expr(kind: &str, v: &Json, maps: &Maps) -> Option<Expr> {
        let name = |k: &str| maps.name(v.get(k)?);
        let expr = |k: &str| maps.expr(v.get(k)?);
        let binder = || Some(v.get("binderInfo")?.str()?.to_owned());
        Some(match kind {
            "bvar" => Expr::Bvar(v.num()?),
            "sort" => Expr::Sort(maps.level(v)?),
            "const" => {
                let Json::List(us) = v.get("us")? else {
                    return None;
                };
                let us = us.iter().map(|u| maps.level(u)).collect::<Option<_>>()?;
                Expr::Const(name("name")?, us)
            }
            "app" => Expr::App(expr("fn")?, expr("arg")?),
            "lam" => Expr::Lam(name("name")?, binder()?, expr("type")?, expr("body")?),
            "forallE" => Expr::Forall(name("name")?, binder()?, expr("type")?, expr("body")?),
            "letE" => {
                let nondep = *v.get("nondep")? == Json::Bool(true);
                let (ty, value) = (expr("type")?, expr("value")?);
                Expr::Let(name("name")?, nondep, ty, value, expr("body")?)
            }
            "proj" => Expr::Proj(name("typeName")?, v.get("idx")?.num()?, expr("struct")?),
            "natVal" => Expr::Nat(v.str()?.to_owned()),
            "strVal" => Expr::Str(v.str()?.to_owned()),
            _ => return None,
        })
    }

    /// The statement in `goal`, which is `∀ P, P.Has Prog.program → statement`. `None` when the
    /// goal is anything else.
    pub(crate) fn for_all_programs(
        &self,
        file: &Export,
        goal: Id,
        given: Given,
    ) -> Option<Statement> {
        let value = file.decl(goal).filter(|d| d.kind == "def")?;
        let value = value.record.expr("value")?;
        let for_all = |e| match self.exprs.get(e) {
            Expr::Forall(_, binder, ty, body) if binder == "default" => Some((*ty, *body)),
            _ => None,
        };
        let is = |e, name| matches!(self.exprs.get(e), Expr::Const(n, us) if *n == name && us.is_empty());
        let app = |e| match self.exprs.get(e) {
            Expr::App(f, a) => Some((*f, *a)),
            _ => None,
        };
        let (program, rest) = for_all(value)?;
        let (has, body) = for_all(rest)?;
        let (has, written) = app(has)?;
        let (has, bound) = app(has)?;
        let right = is(program, given.program)
            && is(has, given.has)
            && matches!(self.exprs.get(bound), Expr::Bvar(0))
            && is(written, given.written);
        right.then_some(Statement { body, goal: value })
    }

    /// The form of `statement` in `file`: unfolds its definitions from the outside until a name of
    /// `forms` is at the head.
    pub(crate) fn form(
        &self,
        file: &Export,
        statement: Statement,
        forms: &[(Id, Form)],
    ) -> Option<Form> {
        // The program and what it has are variables. The goal stands for them: it is a term that
        // has no form.
        let unknown = || Closure {
            expr: statement.goal,
            env: Env(None),
        };
        let mut term = Closure {
            expr: statement.body,
            env: Env(None).with(unknown()).with(unknown()),
        };
        let mut args: Vec<Closure> = Vec::new();
        for _ in 0..10_000 {
            let Closure { expr, env } = term;
            term = match self.exprs.get(expr) {
                Expr::App(f, a) => {
                    args.push(Closure {
                        expr: *a,
                        env: env.clone(),
                    });
                    Closure { expr: *f, env }
                }
                Expr::Lam(_, _, _, body) => Closure {
                    expr: *body,
                    env: env.with(args.pop()?),
                },
                Expr::Let(_, _, _, value, body) => {
                    let value = Closure {
                        expr: *value,
                        env: env.clone(),
                    };
                    Closure {
                        expr: *body,
                        env: env.with(value),
                    }
                }
                Expr::Bvar(i) => env.get(*i)?,
                Expr::Const(name, _) => {
                    if let Some((_, form)) = forms.iter().find(|(f, _)| f == name) {
                        return Some(*form);
                    }
                    let decl = file.decl(*name).filter(|d| d.kind == "def")?;
                    Closure {
                        expr: decl.record.expr("value")?,
                        env: Env(None),
                    }
                }
                _ => return None,
            };
        }
        None
    }

    /// What is wrong with the theorems of `rows`, which are the names of a statement and of its
    /// theorem. `goals` is from before Lean read the proofs, and `checks` from after it. Each
    /// message has the place of its row, if it is about one.
    pub(crate) fn mistakes(
        &self,
        goals: &Export,
        checks: &Export,
        rows: &[(Id, Id)],
    ) -> Vec<(Option<usize>, String)> {
        let mut out = Vec::new();
        for (i, (goal, check)) in rows.iter().enumerate() {
            let is_goal =
                |ty| matches!(self.exprs.get(ty), Expr::Const(n, us) if n == goal && us.is_empty());
            let theorem = checks.decl(*check).filter(|d| d.kind == "thm");
            if !theorem
                .and_then(|d| d.record.expr("type"))
                .is_some_and(is_goal)
            {
                let what = "what Lean checked is not the statement: a file of the proof changes \
                            how Lean reads it";
                out.push((Some(i), what.to_owned()));
            }
        }
        if out.is_empty() {
            let changed = (goals.by_name.keys())
                .filter(|n| goals.decl(**n) != checks.decl(**n))
                .map(|n| self.text(*n))
                .min();
            out.extend(changed.map(|n| {
                let what = format!("'{n}' is not the same after Lean read the proofs");
                (None, what)
            }));
        }
        for (i, (_, check)) in rows.iter().enumerate() {
            let bad: Vec<String> = (self.axioms(checks, vec![*check]).into_iter())
                .filter(|a| !ALLOWED_AXIOMS.contains(&a.as_str()))
                .collect();
            if !bad.is_empty() {
                let sorry = match bad.iter().any(|a| a == "sorryAx") {
                    true => " (the proof has a 'sorry')",
                    false => "",
                };
                let what = format!("the proof uses the axiom {}{sorry}", bad.join(", "));
                out.push((Some(i), what));
            }
        }
        out
    }

    /// The axioms that `theorems` need. A name that is not one of a theorem is an error.
    #[cfg(all(test, feature = "lean-tests"))]
    pub(crate) fn axioms_of_theorems(
        &mut self,
        file: &Export,
        theorems: &[String],
    ) -> Result<BTreeSet<String>, String> {
        let names = (theorems.iter()).map(|t| {
            let name = self.name(&t.split('.').collect::<Vec<_>>());
            let theorem = file.decl(name).filter(|d| d.kind == "thm");
            theorem
                .map(|_| name)
                .ok_or_else(|| format!("no theorem {t}"))
        });
        let names = names.collect::<Result<_, _>>()?;
        Ok(self.axioms(file, names))
    }

    /// The axioms that the declarations `names` need.
    fn axioms(&self, file: &Export, mut names: Vec<Id>) -> BTreeSet<String> {
        let mut seen = HashSet::new();
        let mut exprs = Vec::new();
        let mut seen_exprs = vec![false; self.exprs.items.len()];
        let mut out = BTreeSet::new();
        while let Some(n) = names.pop() {
            let Some(&place) = file.by_name.get(&n).filter(|p| seen.insert(**p)) else {
                continue;
            };
            let decl = &file.decls[place];
            if decl.kind == "axiom" {
                out.insert(self.text(n));
            }
            decl.record.each_expr(&mut |e| exprs.push(e));
            while let Some(e) = exprs.pop() {
                if std::mem::replace(&mut seen_exprs[e as usize], true) {
                    continue;
                }
                match self.exprs.get(e) {
                    Expr::Const(n, _) => names.push(*n),
                    Expr::App(a, b) | Expr::Lam(_, _, a, b) | Expr::Forall(_, _, a, b) => {
                        exprs.extend([*a, *b]);
                    }
                    Expr::Let(_, _, a, b, c) => exprs.extend([*a, *b, *c]),
                    Expr::Proj(n, _, a) => {
                        names.push(*n);
                        exprs.push(*a);
                    }
                    Expr::Bvar(_) | Expr::Sort(_) | Expr::Nat(_) | Expr::Str(_) => {}
                }
            }
        }
        out
    }
}

/// The axioms that a proof may use.
pub(crate) const ALLOWED_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];

impl Export {
    fn decl(&self, name: Id) -> Option<&Decl> {
        self.by_name.get(&name).map(|&i| &self.decls[i])
    }
}

/// The names in the part of a goal that is the same for all statements.
#[derive(Clone, Copy)]
pub(crate) struct Given {
    pub(crate) program: Id,
    pub(crate) has: Id,
    pub(crate) written: Id,
}

/// The part of a goal after `∀ P, P.Has Prog.program →`.
#[derive(Clone, Copy)]
pub(crate) struct Statement {
    body: Id,
    goal: Id,
}

/// A term with the values of its free variables.
#[derive(Clone)]
struct Closure {
    expr: Id,
    env: Env,
}

/// The values of the variables, the innermost first.
#[derive(Clone)]
struct Env(Option<Rc<(Closure, Env)>>);

impl Env {
    fn with(self, value: Closure) -> Self {
        Self(Some(Rc::new((value, self))))
    }

    fn get(&self, place: i64) -> Option<Closure> {
        let mut at = self.0.as_ref()?;
        for _ in 0..place {
            at = at.1.0.as_ref()?;
        }
        Some(at.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "abc";
    const META: &str = r#"{"meta":{"exporter":{"name":"lean4export","version":"3.1.0"},"format":{"version":"3.1.0"},"lean":{"githash":"abc","version":"4.36.0"}}}"#;

    /// A file in which the names 1 to 4 are `S`, `G`, `C`, and `A`, and the terms 0 to 3 are
    /// `Prop`, `S`, `G`, and `A`.
    fn file(decls: &[&str]) -> String {
        let head = [
            META,
            r#"{"in":1,"str":{"pre":0,"str":"S"}}"#,
            r#"{"in":2,"str":{"pre":0,"str":"G"}}"#,
            r#"{"in":3,"str":{"pre":0,"str":"C"}}"#,
            r#"{"in":4,"str":{"pre":0,"str":"A"}}"#,
            r#"{"ie":0,"sort":0}"#,
            r#"{"const":{"name":1,"us":[]},"ie":1}"#,
            r#"{"const":{"name":2,"us":[]},"ie":2}"#,
            r#"{"const":{"name":4,"us":[]},"ie":3}"#,
        ];
        [&head[..], decls].concat().join("\n")
    }

    const S: &str = r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}"#;
    const G: &str = r#"{"def":{"all":[2],"hints":"abbrev","levelParams":[],"name":2,"safety":"safe","type":0,"value":1}}"#;
    const A: &str = r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":1}}"#;
    const C: &str = r#"{"thm":{"all":[3],"levelParams":[],"name":3,"type":2,"value":3}}"#;

    fn mistakes(goals: &[&str], checks: &[&str]) -> Vec<(Option<usize>, String)> {
        let mut t = Terms::new();
        let goals = t.read(&file(goals), COMMIT).unwrap();
        let checks = t.read(&file(checks), COMMIT).unwrap();
        let row = (t.name(&["G"]), t.name(&["C"]));
        t.mistakes(&goals, &checks, &[row])
    }

    #[test]
    fn adr0471_i2_axioms_are_found_from_the_theorem() {
        let found = mistakes(&[S, G], &[S, G, A, C]);
        assert_eq!(
            found,
            [(Some(0), "the proof uses the axiom A, S".to_owned())]
        );
    }

    #[test]
    fn adr0471_i1_other_type_of_the_theorem_is_found() {
        let other = C.replace("\"type\":2", "\"type\":1");
        let found = mistakes(&[S, G], &[S, A, &other]);
        assert!(
            found[0]
                .1
                .starts_with("what Lean checked is not the statement")
        );
        // A definition or an axiom is not a theorem.
        let axiom = r#"{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":2}}"#;
        let found = mistakes(&[S, G], &[S, G, axiom]);
        assert!(
            found[0]
                .1
                .starts_with("what Lean checked is not the statement")
        );
    }

    #[test]
    fn adr0471_i1_changed_definition_of_the_statement_is_found() {
        let other = G.replace("\"value\":1", "\"value\":3");
        let found = mistakes(&[S, G], &[S, &other, A, C]);
        assert_eq!(
            found[0],
            (
                None,
                "'G' is not the same after Lean read the proofs".to_owned()
            )
        );
    }

    #[test]
    fn adr0471_i14_form_is_the_head_of_the_statement() {
        let mut t = Terms::new();
        let given = Given {
            program: t.name(&["P"]),
            has: t.name(&["H"]),
            written: t.name(&["W"]),
        };
        let terms = [
            r#"{"in":5,"str":{"pre":0,"str":"P"}}"#,
            r#"{"in":6,"str":{"pre":0,"str":"H"}}"#,
            r#"{"in":7,"str":{"pre":0,"str":"W"}}"#,
            r#"{"const":{"name":5,"us":[]},"ie":10}"#,
            r#"{"const":{"name":6,"us":[]},"ie":11}"#,
            r#"{"const":{"name":7,"us":[]},"ie":12}"#,
            r#"{"bvar":0,"ie":4}"#,
            r#"{"bvar":1,"ie":13}"#,
            // 15 is `H #0 W`, and 16 is `H #0 S`.
            r#"{"app":{"arg":4,"fn":11},"ie":14}"#,
            r#"{"app":{"arg":12,"fn":14},"ie":15}"#,
            r#"{"app":{"arg":1,"fn":14},"ie":16}"#,
            // The statements: `(fun x => x) S` is 6, `S → S` is 7, and `S #1` is 8.
            r#"{"ie":5,"lam":{"binderInfo":"default","body":4,"name":4,"type":0}}"#,
            r#"{"app":{"arg":1,"fn":5},"ie":6}"#,
            r#"{"forallE":{"binderInfo":"default","body":1,"name":4,"type":1},"ie":7}"#,
            r#"{"app":{"arg":13,"fn":1},"ie":8}"#,
        ];
        let forms = [(t.name(&["S"]), Form::Partial)];
        let goal = t.name(&["G"]);
        // `∀ _ : program, has → statement`, or the statement alone.
        let mut form = |program: u32, binder: &str, has: u32, statement: u32| {
            let for_all = |ty: u32, body: u32, ie: u32| {
                format!(
                    r#"{{"forallE":{{"binderInfo":"{binder}","body":{body},"name":4,"type":{ty}}},"ie":{ie}}}"#
                )
            };
            let inner = for_all(has, statement, 20);
            let outer = for_all(program, 20, 21);
            let g = G.replace("\"value\":1", "\"value\":21");
            let text = file(&[&terms[..], &[&inner, &outer, S, &g]].concat());
            let f = t.read(&text, COMMIT).unwrap();
            let statement = t.for_all_programs(&f, goal, given)?;
            Some(t.form(&f, statement, &forms))
        };
        for (statement, want) in [
            (1, Some(Form::Partial)),
            (6, Some(Form::Partial)),
            (8, Some(Form::Partial)),
            (7, None),
            (5, None),
            (13, None),
            (2, None), // the goal itself
        ] {
            assert_eq!(
                form(10, "default", 15, statement),
                Some(want),
                "{statement}"
            );
        }
        assert_eq!(form(1, "default", 15, 1), None, "not about programs");
        assert_eq!(form(10, "default", 16, 1), None, "another program");
        assert_eq!(form(10, "default", 1, 1), None, "another hypothesis");
        assert_eq!(form(10, "implicit", 15, 1), None, "another binder");
        let f = t.read(&file(&[S, G]), COMMIT).unwrap();
        assert!(t.for_all_programs(&f, goal, given).is_none(), "no programs");
    }

    #[test]
    fn adr0471_i1_unknown_records_are_errors() {
        let mut t = Terms::new();
        let twice = file(&[S, S]);
        let other = file(&[&S.replace("axiom", "unknown")]);
        let missing = file(&[&S.replace("\"type\":0", "\"type\":99")]);
        let old = file(&[]).replace(
            "\"version\":\"3.1.0\"},\"lean\"",
            "\"version\":\"2.0.0\"},\"lean\"",
        );
        for bad in [&twice, &other, &missing, &old, "", "{"] {
            assert!(t.read(bad, COMMIT).is_err(), "{bad}");
        }
        assert!(t.read(&file(&[S]), "abd").is_err());
        assert!(t.read(&file(&[S]), COMMIT).is_ok());
    }
}
