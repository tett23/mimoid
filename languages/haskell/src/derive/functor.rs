//! `deriving (Functor, Foldable, Traversable)` for the last type parameter (ADR 0183).

use super::{DataShape, P, pat, text};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeMap;

/// The context of a derived instance: the constraints of the fields, which the inference
/// simplifies (ADR 0221).
pub(crate) const DERIVED_CONTEXT: &str = "DerivedContext";

/// The type of a field.
#[derive(Clone)]
enum Field {
    Var(String),
    Con(String),
    App(Box<Field>, Box<Field>),
    Fun(Box<Field>, Box<Field>),
    Tuple(Vec<Field>),
    /// A type that is not taken apart, with its names.
    Other(Vec<String>),
}

/// The type synonyms of a module: their parameters and right-hand sides.
pub(super) type Synonyms<'a> = BTreeMap<String, (Vec<String>, &'a CstNode)>;

pub(super) fn synonyms<'a>(decls: &[&'a CstNode]) -> Synonyms<'a> {
    decls
        .iter()
        .filter_map(|td| {
            let d = td.child_rule("TypeDecl")?;
            let params = d.child_rules("TyParam");
            let params = params
                .iter()
                .filter_map(|p| p.child_rule("VarId").map(text))
                .collect();
            Some((
                text(d.child_rule("ConId")?),
                (params, d.child_rule("TypeExpr")?),
            ))
        })
        .collect()
}

fn names(n: &CstNode, out: &mut Vec<String>) {
    if n.kind == "VarId" {
        out.push(text(n));
    }
    for c in n.children.iter().filter(|c| !c.is_token) {
        names(c, out);
    }
}

/// Reads types with `vars` for the type variables.
struct Reader<'a> {
    synonyms: &'a Synonyms<'a>,
    vars: BTreeMap<String, Field>,
    /// The number of synonyms around the type. A cycle is an error of the inference.
    depth: usize,
}

impl Reader<'_> {
    fn expr(&self, te: &CstNode) -> Field {
        let is_plain = te.child_rule("Forall").is_none() && !te.has_token("=>");
        if !is_plain || te.child_rule("TypeExpr").is_some() {
            return self.other(te);
        }
        let mut tys = te.child_rules("TypeApp").into_iter().map(|a| self.app(a));
        let first = tys.next().unwrap_or(Field::Other(Vec::new()));
        let mut all = vec![first];
        all.extend(tys);
        let last = all.pop().expect("a type");
        all.into_iter()
            .rev()
            .fold(last, |r, a| Field::Fun(Box::new(a), Box::new(r)))
    }

    fn other(&self, n: &CstNode) -> Field {
        let mut found = Vec::new();
        names(n, &mut found);
        let found = found.into_iter().flat_map(|v| match self.vars.get(&v) {
            Some(t) => t.names(),
            None => vec![v],
        });
        Field::Other(found.collect())
    }

    fn app(&self, ta: &CstNode) -> Field {
        let atoms = ta.child_rules("TypeAtom");
        let args = atoms.iter().skip(1).map(|a| self.atom(a)).collect();
        match atoms.first() {
            Some(f) => match f.child_rule("QConId") {
                Some(q) => self.con(text(q), args),
                None => apply(self.atom(f), args),
            },
            None => self.other(ta),
        }
    }

    /// The type constructor or the synonym `name` at `args`.
    fn con(&self, name: String, mut args: Vec<Field>) -> Field {
        if self.depth < 50
            && let Some((params, rhs)) = self.synonyms.get(&name)
            && args.len() >= params.len()
        {
            let rest = args.split_off(params.len());
            let inner = Reader {
                synonyms: self.synonyms,
                vars: params.iter().cloned().zip(args).collect(),
                depth: self.depth + 1,
            };
            return apply(inner.expr(rhs), rest);
        }
        apply(Field::Con(name), args)
    }

    fn atom(&self, at: &CstNode) -> Field {
        if let Some(q) = at.child_rule("QConId") {
            return self.con(text(q), Vec::new());
        }
        if let Some(v) = at.child_rule("VarId") {
            let v = text(v);
            return self.vars.get(&v).cloned().unwrap_or(Field::Var(v));
        }
        if at.child_rule("UnboxedType").is_some() {
            return self.other(at);
        }
        let tes = at.child_rules("TypeExpr");
        match (at.child_rule("LBrack").is_some(), &tes[..]) {
            (true, [t]) => apply(Field::Con("[]".to_owned()), vec![self.expr(t)]),
            (false, [t]) => self.expr(t),
            (false, [_, ..]) => Field::Tuple(tes.iter().map(|t| self.expr(t)).collect()),
            // `()`, `(,)`, `(->)` and `[]`.
            _ => Field::Con(text(at)),
        }
    }
}

/// The type constructor of each field of the constructor `cd`, through the synonyms of the
/// module. `None` stands for any other type.
pub(super) fn field_constructors(cd: &CstNode, synonyms: &Synonyms<'_>) -> Vec<Option<String>> {
    let reader = Reader {
        synonyms,
        vars: BTreeMap::new(),
        depth: 0,
    };
    let con = |f: Field| match f {
        Field::Con(name) => Some(name),
        _ => None,
    };
    let args = cd
        .child_rules("ArgType")
        .into_iter()
        .map(|a| a.child_rule("TypeAtom").and_then(|t| con(reader.atom(t))));
    let fields = cd.child_rules("FieldDecl").into_iter().flat_map(|fd| {
        let c = fd.child_rule("TypeExpr").and_then(|t| con(reader.expr(t)));
        let names = fd.child_rules("VarId").len();
        std::iter::repeat_n(c, names)
    });
    args.chain(fields).collect()
}

fn apply(f: Field, args: Vec<Field>) -> Field {
    match (&f, args.len()) {
        (Field::Con(c), 2) if c.trim_matches(['(', ')', ' '].as_slice()) == "->" => {
            let mut args = args.into_iter().map(Box::new);
            let (a, r) = (args.next(), args.next());
            Field::Fun(a.expect("an argument"), r.expect("a result"))
        }
        (Field::Con(c), n) if n > 1 && c.starts_with("(,") && c.matches(',').count() + 1 == n => {
            Field::Tuple(args)
        }
        _ => args
            .into_iter()
            .fold(f, |f, a| Field::App(Box::new(f), Box::new(a))),
    }
}

impl Field {
    fn names(&self) -> Vec<String> {
        match self {
            Field::Var(v) => vec![v.clone()],
            Field::Con(_) => Vec::new(),
            Field::App(a, b) | Field::Fun(a, b) => [a.names(), b.names()].concat(),
            Field::Tuple(ts) => ts.iter().flat_map(Field::names).collect(),
            Field::Other(vs) => vs.clone(),
        }
    }

    fn uses(&self, v: &str) -> bool {
        self.names().iter().any(|n| n == v)
    }

    /// The type as an argument in the source.
    fn source(&self) -> String {
        self.source_at(&|_| None)
    }

    /// The same with the source that `at` gives for a variable.
    fn source_at(&self, at: &dyn Fn(&str) -> Option<String>) -> String {
        match self {
            Field::Var(n) => at(n).unwrap_or_else(|| n.clone()),
            Field::Con(n) => n.clone(),
            Field::App(a, b) => format!("({} {})", a.source_at(at), b.source_at(at)),
            Field::Fun(a, b) => format!("({} -> {})", a.source_at(at), b.source_at(at)),
            Field::Tuple(ts) => {
                let ts: Vec<String> = ts.iter().map(|t| t.source_at(at)).collect();
                format!("({})", ts.join(", "))
            }
            Field::Other(_) => "_".to_owned(),
        }
    }
}

/// Where the last type parameter is in a field.
enum Place {
    Nowhere,
    Here,
    Tuple(Vec<Place>),
    /// In the last argument of a type, whose instance maps over it.
    In(Box<Place>),
    /// In the result of a function.
    Result(Box<Place>),
}

struct Deriving<'a> {
    class: &'a str,
    /// The last type parameter.
    last: &'a str,
    /// The types whose instances the fields need.
    needs: Vec<String>,
    fresh: usize,
}

impl Deriving<'_> {
    fn place(&mut self, t: &Field) -> Result<Place, &'static str> {
        if !t.uses(self.last) {
            return Ok(Place::Nowhere);
        }
        match t {
            Field::Var(_) => Ok(Place::Here),
            Field::Tuple(ts) => {
                let ts = ts.iter().map(|t| self.place(t)).collect::<Result<_, _>>()?;
                Ok(Place::Tuple(ts))
            }
            Field::App(f, _) if f.uses(self.last) => Err("an argument of a type before the last"),
            Field::App(f, a) => {
                if has_other(f) {
                    return Err("a type that is not supported");
                }
                let need = f.source();
                if !self.needs.contains(&need) {
                    self.needs.push(need);
                }
                Ok(Place::In(Box::new(self.place(a)?)))
            }
            Field::Fun(..) if self.class != "Functor" => Err("a function type"),
            Field::Fun(a, _) if a.uses(self.last) => Err("the argument of a function"),
            Field::Fun(_, r) => Ok(Place::Result(Box::new(self.place(r)?))),
            Field::Con(_) | Field::Other(_) => Err("a type that is not supported"),
        }
    }

    fn var(&mut self, prefix: &str) -> String {
        self.fresh += 1;
        format!("{prefix}{}", self.fresh)
    }

    /// `case x of (y1, y2) -> body`, with the names of the components.
    fn untuple(
        &mut self,
        x: &str,
        n: usize,
        body: impl FnOnce(&mut Self, &[String]) -> String,
    ) -> String {
        let ys: Vec<String> = (0..n).map(|_| self.var("y")).collect();
        let body = body(self, &ys);
        format!("(case {x} of {{ ({}) -> {body} }})", ys.join(", "))
    }

    fn fmap(&mut self, p: &Place, x: &str) -> String {
        match p {
            Place::Nowhere => x.to_owned(),
            Place::Here => format!("(f {x})"),
            Place::Tuple(ps) => self.untuple(x, ps.len(), |s, ys| {
                let es: Vec<String> = ps.iter().zip(ys).map(|(p, y)| s.fmap(p, y)).collect();
                format!("({})", es.join(", "))
            }),
            Place::In(p) if matches!(**p, Place::Here) => format!("({P}fmap f {x})"),
            Place::In(p) => {
                let y = self.var("y");
                format!("({P}fmap (\\{y} -> {}) {x})", self.fmap(p, &y))
            }
            Place::Result(p) => {
                let y = self.var("y");
                format!("(\\{y} -> {})", self.fmap(p, &format!("({x} {y})")))
            }
        }
    }

    /// The fold of `x` from the right, which starts with `z`.
    fn foldr(&mut self, p: &Place, x: &str, z: String) -> String {
        match p {
            Place::Nowhere | Place::Result(_) => z,
            Place::Here => format!("(f {x} {z})"),
            Place::Tuple(ps) => self.untuple(x, ps.len(), |s, ys| {
                let all = ps.iter().zip(ys).rev();
                all.fold(z, |z, (p, y)| s.foldr(p, y, z))
            }),
            Place::In(p) if matches!(**p, Place::Here) => format!("({P}foldr f {z} {x})"),
            Place::In(p) => {
                let (y, w) = (self.var("y"), self.var("w"));
                let body = self.foldr(p, &y, w.clone());
                format!("({P}foldr (\\{y} {w} -> {body}) {z} {x})")
            }
        }
    }

    /// The `foldMap` of the values `xs`, if one of them has elements.
    fn fold_map(&mut self, ps: &[Place], xs: &[String]) -> Option<String> {
        let mut parts = Vec::new();
        for (p, x) in ps.iter().zip(xs) {
            parts.extend(match p {
                Place::Nowhere | Place::Result(_) => None,
                Place::Here => Some(format!("(f {x})")),
                Place::Tuple(ps) => Some(self.untuple(x, ps.len(), |s, ys| {
                    s.fold_map(ps, ys).unwrap_or_else(|| format!("{P}mempty"))
                })),
                Place::In(p) if matches!(**p, Place::Here) => Some(format!("({P}foldMap f {x})")),
                Place::In(p) => {
                    let y = self.var("y");
                    let body = self.fold_map(std::slice::from_ref(p), std::slice::from_ref(&y))?;
                    Some(format!("({P}foldMap (\\{y} -> {body}) {x})"))
                }
            });
        }
        let last = parts.pop()?;
        let all = parts.into_iter().rev();
        Some(all.fold(last, |r, e| format!("({P}mappend {e} {r})")))
    }

    /// Whether the values `xs` have no elements, or nothing if one is an element.
    fn null(&mut self, ps: &[Place], xs: &[String]) -> Option<String> {
        let mut parts = Vec::new();
        for (p, x) in ps.iter().zip(xs) {
            match p {
                Place::Nowhere | Place::Result(_) => {}
                Place::Here => return None,
                Place::Tuple(ps) => {
                    let ys: Vec<String> = ps.iter().map(|_| self.var("y")).collect();
                    let body = self.null(ps, &ys)?;
                    parts.push(format!("(case {x} of {{ ({}) -> {body} }})", ys.join(", ")));
                }
                Place::In(p) => {
                    let (y, w) = (self.var("y"), self.var("w"));
                    parts.push(
                        match self.null(std::slice::from_ref(p), std::slice::from_ref(&y)) {
                            None => format!("({P}null {x})"),
                            Some(e) => {
                                format!("({P}foldr (\\{y} {w} -> {e} {P}&& {w}) {P}True {x})")
                            }
                        },
                    );
                }
            }
        }
        Some(if parts.is_empty() {
            format!("{P}True")
        } else {
            format!("({})", parts.join(&format!(" {P}&& ")))
        })
    }

    /// The traversal of `xs`, which gives `build` of the new values.
    fn traverse(
        &mut self,
        ps: &[Place],
        xs: &[String],
        build: &dyn Fn(&[String]) -> String,
    ) -> String {
        let mut new = Vec::new();
        let mut params = Vec::new();
        let mut effects = Vec::new();
        for (p, x) in ps.iter().zip(xs) {
            let effect = match p {
                Place::Nowhere | Place::Result(_) => {
                    new.push(x.clone());
                    continue;
                }
                Place::Here => format!("(f {x})"),
                Place::Tuple(ps) => self.untuple(x, ps.len(), |s, ys| {
                    s.traverse(ps, ys, &|es| format!("({})", es.join(", ")))
                }),
                Place::In(p) if matches!(**p, Place::Here) => format!("({P}traverse f {x})"),
                Place::In(p) => {
                    let y = self.var("y");
                    let one = std::slice::from_ref(&y);
                    let body = self.traverse(std::slice::from_ref(p), one, &|es| es[0].clone());
                    format!("({P}traverse (\\{y} -> {body}) {x})")
                }
            };
            let b = self.var("b");
            params.push(b.clone());
            new.push(b);
            effects.push(effect);
        }
        let built = build(&new);
        match &effects[..] {
            [] => format!("({P}pure {built})"),
            [e] if built == params[0] => e.clone(),
            [e, rest @ ..] => rest.iter().fold(
                format!("({P}fmap (\\{} -> {built}) {e})", params.join(" ")),
                |acc, e| format!("({acc} {P}<*> {e})"),
            ),
        }
    }
}

/// The types of the fields of the constructor `cd`, with the names `params` for the parameters.
fn field_types(cd: &CstNode, params: &[String], synonyms: &Synonyms<'_>) -> Vec<Field> {
    // The result of a constructor in the `where` form can name the parameters otherwise.
    let vars = cd
        .child_rule("GadtResult")
        .and_then(|r| r.child_rule("TypeApp"));
    let vars = vars
        .map(|ta| ta.child_rules("TypeAtom"))
        .unwrap_or_default()
        .iter()
        .skip(1)
        .map(|a| text(a))
        .zip(params.iter().cloned().map(Field::Var))
        .collect();
    let reader = Reader {
        synonyms,
        vars,
        depth: 0,
    };
    let mut types: Vec<Field> = cd
        .child_rules("ArgType")
        .iter()
        .filter_map(|a| a.child_rule("TypeAtom"))
        .map(|a| reader.atom(a))
        .collect();
    for fd in cd.child_rules("FieldDecl") {
        if let Some(t) = fd.child_rule("TypeExpr") {
            types.extend(fd.child_rules("VarId").iter().map(|_| reader.expr(t)));
        }
    }
    types
}

/// The types of the fields of `cd` as arguments in the source, with the source `args` for the
/// parameters `params`. Nothing if one is not taken apart.
pub(super) fn field_types_at(
    cd: &CstNode,
    params: &[String],
    args: &[String],
    synonyms: &Synonyms<'_>,
) -> Option<Vec<String>> {
    let known: BTreeMap<&String, &String> = params.iter().zip(args).collect();
    let at = |v: &str| known.get(&v.to_owned()).map(|a| (*a).clone());
    let types = field_types(cd, params, synonyms);
    types
        .iter()
        .map(|t| (!has_other(t)).then(|| t.source_at(&at)))
        .collect()
}

/// The types of the fields of the data type `dd` as arguments in the source, each once. A type
/// that is not taken apart is not there: the code that uses the field reports it.
pub(super) fn field_sources(
    dd: &CstNode,
    params: &[String],
    synonyms: &Synonyms<'_>,
) -> Vec<String> {
    let mut out = Vec::new();
    for cd in dd.child_rules("ConDef") {
        for t in field_types(cd, params, synonyms) {
            let source = t.source();
            if !has_other(&t) && !out.contains(&source) {
                out.push(source);
            }
        }
    }
    out
}

fn has_other(t: &Field) -> bool {
    match t {
        Field::Var(_) | Field::Con(_) => false,
        Field::App(a, b) | Field::Fun(a, b) => has_other(a) || has_other(b),
        Field::Tuple(ts) => ts.iter().any(has_other),
        Field::Other(_) => true,
    }
}

/// The instance of `class` for the data type `dd`.
pub(super) fn derive(
    class: &str,
    dd: &CstNode,
    s: &DataShape,
    synonyms: &Synonyms<'_>,
) -> Result<String, String> {
    let fail = |why: &str| {
        format!(
            "cannot derive an instance of '{class}' for '{}': {why}",
            s.name
        )
    };
    let (last, params) = s
        .params
        .split_last()
        .ok_or_else(|| fail("it has no type parameter"))?;
    let mut d = Deriving {
        class,
        last,
        needs: Vec::new(),
        fresh: 0,
    };
    let mut body = String::new();
    let mut ctors = Vec::new();
    for (cd, (c, ..)) in dd.child_rules("ConDef").into_iter().zip(&s.ctors) {
        let types = field_types(cd, &s.params, synonyms);
        let places = types
            .iter()
            .map(|t| d.place(t))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|why| {
                fail(&format!(
                    "the constructor '{c}' has the type variable '{last}' in {why}"
                ))
            })?;
        ctors.push((c, places));
    }
    for (c, places) in &ctors {
        let n = places.len();
        let xs: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
        let p = pat(c, n, "a");
        let build = |es: &[String]| {
            if es.is_empty() {
                (*c).clone()
            } else {
                format!("({c} {})", es.join(" "))
            }
        };
        match class {
            "Functor" => {
                let es: Vec<String> = places.iter().zip(&xs).map(|(p, x)| d.fmap(p, x)).collect();
                body.push_str(&format!("  fmap f {p} = {}\n", build(&es)));
            }
            "Foldable" => {
                let all = places.iter().zip(&xs).rev();
                let folded = all.fold("z".to_owned(), |z, (p, x)| d.foldr(p, x, z));
                body.push_str(&format!("  foldr f z {p} = {folded}\n"));
            }
            _ => {
                let e = d.traverse(places, &xs, &build);
                body.push_str(&format!("  traverse f {p} = {e}\n"));
            }
        }
    }
    if class == "Foldable" {
        // The equations of a method stay together.
        for (c, places) in &ctors {
            let xs: Vec<String> = (0..places.len()).map(|i| format!("a{i}")).collect();
            let e = d
                .fold_map(places, &xs)
                .unwrap_or_else(|| format!("{P}mempty"));
            body.push_str(&format!("  foldMap f {} = {e}\n", pat(c, xs.len(), "a")));
        }
        for (c, places) in &ctors {
            let xs: Vec<String> = (0..places.len()).map(|i| format!("a{i}")).collect();
            let e = d.null(places, &xs).unwrap_or_else(|| format!("{P}False"));
            body.push_str(&format!("  null {} = {e}\n", pat(c, xs.len(), "a")));
        }
    }
    if ctors.is_empty() {
        body.push_str(&match class {
            "Functor" => "  fmap _ z = case z of { }\n".to_owned(),
            "Foldable" => format!("  foldMap _ _ = {P}mempty\n"),
            _ => format!("  traverse _ z = {P}pure (case z of {{ }})\n"),
        });
    }
    let context: Vec<String> = d.needs.iter().map(|t| format!("{P}{class} {t}")).collect();
    let context = if context.is_empty() {
        String::new()
    } else {
        format!("({}) => ", context.join(", "))
    };
    let ty = if params.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, params.join(" "))
    };
    Ok(format!("instance {context}{P}{class} {ty} where\n{body}"))
}
