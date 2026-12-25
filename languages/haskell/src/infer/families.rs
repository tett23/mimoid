//! Type families and the equality constraint `~` (ADR 0183, 0221).
//!
//! An equality is a constraint of the class `EQUAL` while it is solved, but it has no dictionary:
//! a scheme, a class and an instance keep their equalities apart from their other constraints.

use super::{
    Given, Infer, Place, R, TyConv, TypeEntity, Wanted, at_place, could_match, display_ty,
    forall_vars, has_gen, is_conname, match_heads, place, text,
};
use crate::resolve::has_var;
use crate::types::{Dict, HaskellFamilyInstance, Pred, Scheme, Ty, base_of, tapp, tapps, tcon};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The class of the constraint `a ~ b`.
pub(crate) const EQUAL: &str = "~";

/// How many reductions of a type family can be inside each other, as in `resolve_instance`.
const MAX_REDUCTIONS: u32 = 200;

/// How often [`Infer::bind_cycle`] can follow from itself. `a ~ [F a]` never ends if `F [x]` is
/// `[F x]`.
const MAX_CYCLES: u32 = 8;

/// `type family F a b`, at the top level or in a class.
#[derive(Clone, Debug)]
pub struct FamilyInfo {
    pub arity: usize,
    /// The class that has it, by its qualified name, and for each parameter of the family the
    /// number of the class parameter that it is.
    pub class: Option<(String, Vec<Option<usize>>)>,
}

/// An equality that may be used where it is assumed.
#[derive(Clone, Debug)]
pub(super) enum Rule {
    /// The variable is this type.
    Var(u32, Ty),
    /// The type family at these types is this type.
    Family(String, Vec<Ty>, Ty),
}

pub(crate) fn equality(a: Ty, b: Ty) -> Pred {
    Pred {
        class: EQUAL.to_owned(),
        args: vec![a, b],
    }
}

/// The constraints of `preds` that have dictionaries, and the equalities.
pub(super) fn split_equalities(preds: Vec<Pred>) -> (Vec<Pred>, Vec<(Ty, Ty)>) {
    let (equal, preds): (Vec<Pred>, Vec<Pred>) = preds.into_iter().partition(|p| p.class == EQUAL);
    let sides = |p: Pred| <[Ty; 2]>::try_from(p.args).ok().map(<(Ty, Ty)>::from);
    (preds, equal.into_iter().filter_map(sides).collect())
}

pub(crate) fn map_equalities(eqs: &[(Ty, Ty)], f: impl Fn(&Ty) -> Ty) -> Vec<(Ty, Ty)> {
    eqs.iter().map(|(a, b)| (f(a), f(b))).collect()
}

/// The result of the instance in `instances` for a type family at `args`.
pub(crate) fn family_result<'a>(
    instances: impl IntoIterator<Item = &'a HaskellFamilyInstance>,
    args: &[Ty],
) -> Option<Ty> {
    instances.into_iter().find_map(|i| {
        let mut sub = BTreeMap::new();
        match_heads(&i.args, args, &mut sub).then(|| i.result.map_gen(&|g| sub[&g].clone()))
    })
}

/// The name and the arguments of a type constructor, or of a type that may be one.
pub(crate) fn head_and_args(t: &Ty) -> Option<(&str, Vec<&Ty>)> {
    let mut args = Vec::new();
    let mut t = t;
    while let Ty::App(f, a) = t {
        args.push(&**a);
        t = f;
    }
    args.reverse();
    match t {
        Ty::Con(c) => Some((c, args)),
        _ => None,
    }
}

impl Infer<'_> {
    /// The type family and its arguments, if `t` is one with all its arguments.
    pub(super) fn family_app<'t>(&self, t: &'t Ty) -> Option<(&'t str, Vec<&'t Ty>)> {
        if self.families.is_empty() {
            return None;
        }
        head_and_args(t)
            .filter(|(c, args)| self.families.get(*c).is_some_and(|f| f.arity == args.len()))
    }

    /// The type that `t` stands for, if it is a type family that an instance or an assumption
    /// decides.
    pub(super) fn reduce(&self, t: &Ty) -> Option<Ty> {
        let (family, args) = self.family_app(t)?;
        if self.reductions.get() > MAX_REDUCTIONS {
            return None;
        }
        self.reductions.set(self.reductions.get() + 1);
        let args: Vec<Ty> = args.into_iter().map(|a| self.zonk(a)).collect();
        // Past the limit, the counter stays there for `check_reductions`.
        if self.reductions.get() > MAX_REDUCTIONS {
            return None;
        }
        let known = self.prog.family_instances.get(family).into_iter().flatten();
        let own = self
            .own_family_instances
            .iter()
            .filter(|i| i.family == family);
        let result = family_result(known.chain(own), &args).or_else(|| {
            self.rules().find_map(|r| match r {
                Rule::Family(f, of, t)
                    if f == family
                        && of.len() == args.len()
                        && of.iter().zip(&args).all(|(a, b)| self.substituted(a) == *b) =>
                {
                    Some(t.clone())
                }
                _ => None,
            })
        });
        let result = result.map(|t| self.prune(&t));
        if self.reductions.get() <= MAX_REDUCTIONS {
            self.reductions.set(self.reductions.get() - 1);
        }
        result
    }

    /// Fails if some type family never came to an end.
    pub(super) fn check_reductions(&self) -> R<()> {
        if self.reductions.get() > MAX_REDUCTIONS {
            return Err(format!(
                "reducing a type family goes deeper than {MAX_REDUCTIONS}"
            ));
        }
        Ok(())
    }

    /// The equalities that may be used here, those of inner scopes first.
    fn rules(&self) -> impl Iterator<Item = &Rule> {
        std::iter::successors(Some(self.given_scope), |s| self.given_scopes[*s].parent)
            .flat_map(|s| &self.given_scopes[s].rules)
    }

    /// The type that an assumption gives the variable `v`.
    pub(super) fn assumed_var(&self, v: u32) -> Option<Ty> {
        self.rules().find_map(|r| match r {
            Rule::Var(w, t) if *w == v => Some(t.clone()),
            _ => None,
        })
    }

    /// `t` with the types of its variables, but without reducing type families.
    fn substituted(&self, t: &Ty) -> Ty {
        match t {
            Ty::Var(v) => match &self.subst[*v as usize] {
                Some(t) => self.substituted(t),
                None => t.clone(),
            },
            Ty::App(f, a) => Ty::App(Box::new(self.substituted(f)), Box::new(self.substituted(a))),
            Ty::Forall(q) => q.map(&|t| self.substituted(t)),
            _ => t.clone(),
        }
    }

    /// The type variables of `t` that are not decided yet.
    fn has_flexible(&self, t: &Ty) -> bool {
        let mut vs = Vec::new();
        t.vars(&mut vs);
        vs.iter().any(|v| !self.rigid[*v as usize])
    }

    /// Whether `t`, whose variables have their types, has a type family that waits for one.
    pub(super) fn waits_for_family(&self, t: &Ty) -> bool {
        if self.families.is_empty() {
            return false;
        }
        match t {
            _ if self.family_app(t).is_some() => self.has_flexible(t),
            Ty::App(f, a) => self.waits_for_family(f) || self.waits_for_family(a),
            Ty::Forall(q) => q.types().any(|t| self.waits_for_family(t)),
            _ => false,
        }
    }

    /// The first type family in `t`, applied.
    fn family_in(&self, t: &Ty) -> Option<Ty> {
        if self.family_app(t).is_some() {
            return Some(t.clone());
        }
        match t {
            Ty::App(f, a) => self.family_in(f).or_else(|| self.family_in(a)),
            Ty::Forall(q) => q.types().find_map(|t| self.family_in(t)),
            _ => None,
        }
    }

    /// The heads of instances have no type family.
    pub(super) fn check_no_family(&self, heads: &[Ty], what: &str) -> R<()> {
        match heads.iter().find_map(|t| self.family_in(t)) {
            Some(t) => Err(format!(
                "the type family application '{}' cannot be in the head of {what}",
                display_ty(&t)
            )),
            None => Ok(()),
        }
    }

    /// Whether `v` is in `t` outside every type family.
    pub(super) fn occurs_outside_families(&self, v: u32, t: &Ty) -> bool {
        match self.prune(t) {
            Ty::Var(w) => w == v,
            t if self.family_app(&t).is_some() => false,
            Ty::App(f, a) => {
                self.occurs_outside_families(v, &f) || self.occurs_outside_families(v, &a)
            }
            Ty::Forall(q) => q.types().any(|t| self.occurs_outside_families(v, t)),
            _ => false,
        }
    }

    /// Whether [`Infer::bind_cycle`] applies to `t`, which contains `v` only in type families.
    pub(super) fn may_break_cycle(&self, v: u32, t: &Ty) -> bool {
        let t = self.zonk(t);
        self.family_app(&t).is_none()
            && !matches!(t, Ty::Forall(_))
            && self.cycle_vars.get(&v).is_none_or(|n| *n < MAX_CYCLES)
    }

    /// Makes `v` equal to `t`, which contains `v` only in type families, as GHC does. Each of
    /// those becomes a new variable `w` that must be equal to it: `m ~ ST (PrimState m)` gives
    /// `m := ST w` and `w ~ PrimState (ST w)`, which `PrimState (ST w) = w` solves.
    pub(super) fn bind_cycle(&mut self, v: u32, t: &Ty) -> R<()> {
        let mut families = Vec::new();
        let t = self.cut_families(v, &self.zonk(t), &mut families);
        self.bind(v, &t)?;
        families
            .into_iter()
            .try_for_each(|(w, family)| self.unify_types(&w, &family))
    }

    fn cut_families(&mut self, v: u32, t: &Ty, families: &mut Vec<(Ty, Ty)>) -> Ty {
        if self.family_app(t).is_some() && has_var(t, v) {
            let w = self.fresh_at(self.levels[v as usize]);
            if let Ty::Var(w) = w {
                let before = self.cycle_vars.get(&v).copied().unwrap_or(0);
                self.cycle_vars.insert(w, before + 1);
            }
            families.push((w.clone(), t.clone()));
            return w;
        }
        match t {
            Ty::App(f, a) => tapp(
                self.cut_families(v, f, families),
                self.cut_families(v, a, families),
            ),
            t => t.clone(),
        }
    }

    /// Whether the variable `v` may be decided here. Where an equality about types from outside
    /// is assumed, the variables from outside may not, because their types could depend on it.
    pub(super) fn is_touchable(&self, v: u32) -> bool {
        !self.has_closed_scopes
            || self
                .closed_level(self.given_scope)
                .is_none_or(|l| self.levels[v as usize] > l)
    }

    pub(super) fn closed_level(&self, scope: usize) -> Option<u32> {
        std::iter::successors(Some(scope), |s| self.given_scopes[*s].parent)
            .filter_map(|s| self.given_scopes[s].closed)
            .max()
    }

    /// The types `a` and `b`, one of which is a type family that nothing decides, must be equal.
    pub(super) fn unify_family(&mut self, a: &Ty, b: &Ty) -> R<()> {
        let (a, b) = (self.zonk(a), self.zonk(b));
        if a == b {
            return Ok(());
        }
        if self.has_flexible(&a) || self.has_flexible(&b) {
            self.stuck.push((a, b));
            return Ok(());
        }
        Err(format!(
            "type mismatch: expected '{}', found '{}'",
            display_ty(&a),
            display_ty(&b)
        ))
    }

    /// Makes a constraint of each equality that `unify` could not decide yet.
    pub(super) fn defer_stuck(&mut self) {
        for (a, b) in std::mem::take(&mut self.stuck) {
            self.want_at(self.here, equality(a, b));
        }
    }

    /// The use of a type with `equalities` needs them.
    pub(super) fn require_equalities(&mut self, equalities: &[(Ty, Ty)], vars: &[Ty]) {
        for (a, b) in equalities {
            let at = |t: &Ty| t.map_gen(&|i| vars[i as usize].clone());
            let (a, b) = (at(a), at(b));
            if let Err(e) = self.unify(&a, &b) {
                let id = self.new_evidence(equality(a, b), None);
                self.failed.insert(id, (self.here, e));
            }
        }
    }

    /// Solves the equality `p` of `w` as far as possible. `false` if it has to wait.
    pub(super) fn solve_equality(&mut self, w: &Wanted, p: &Pred) -> R<bool> {
        let [a, b] = &p.args[..] else {
            return Err("bad equality".to_owned());
        };
        let r = self.unify_types(a, b);
        let stuck = std::mem::take(&mut self.stuck);
        r?;
        if let [(x, y)] = &stuck[..]
            && ((x, y) == (a, b) || (x, y) == (b, a))
        {
            return Ok(false);
        }
        for (a, b) in stuck {
            let id = self.new_evidence(equality(a, b), Some(w.id));
            self.wanted.push(Wanted { id, ..*w });
        }
        self.evidence[w.id].ev = Some(super::Ev::Dict(Dict::Param(String::new())));
        Ok(true)
    }

    /// An instance for `p`, whichever it is, has the equalities of the class and its
    /// superclasses: they decide types of `p`. Whether `w` gave new ones.
    pub(super) fn want_superclass_equalities(&mut self, w: &Wanted, p: &Pred) -> bool {
        if !self.has_class_equalities || p.class == EQUAL || !self.expanded.insert(w.id) {
            return false;
        }
        let of_class = self.given_closure(&Given {
            pred: p.clone(),
            dict: Dict::Param(String::new()),
            last: false,
        });
        let equalities = self.given_equalities(&of_class);
        for (a, b) in &equalities {
            let id = self.new_evidence(equality(a.clone(), b.clone()), Some(w.id));
            self.wanted.push(Wanted { id, ..*w });
        }
        !equalities.is_empty()
    }

    /// The equalities that the classes of `givens` have.
    pub(super) fn given_equalities(&self, givens: &[Given]) -> Vec<(Ty, Ty)> {
        let mut out = Vec::new();
        for g in givens {
            if let Ok(ci) = self.class_info(&g.pred.class) {
                let at = |t: &Ty| t.map_gen(&|i| g.pred.args[i as usize].clone());
                out.extend(map_equalities(&ci.equalities, at));
            }
        }
        out
    }

    /// Lets the current scope use that `a` and `b` are equal. The types that the scope brings
    /// have a level above `outer`.
    pub(super) fn assume_equal(&mut self, a: &Ty, b: &Ty, outer: u32) -> R<()> {
        let mut todo = vec![(a.clone(), b.clone())];
        while let Some((a, b)) = todo.pop() {
            let (a, b) = (self.zonk(&a), self.zonk(&b));
            if a == b {
                continue;
            }
            let is_new = |v: &u32| self.rigid[*v as usize] && self.levels[*v as usize] > outer;
            let new_var = |t: &Ty| matches!(t, Ty::Var(v) if is_new(v));
            // The left side is a new variable, or else a type family, or else any variable.
            let rank = |t: &Ty| match t {
                t if new_var(t) => 0,
                t if self.family_app(t).is_some() => 1,
                Ty::Var(_) => 2,
                _ => 3,
            };
            let (a, b) = if rank(&b) < rank(&a) { (b, a) } else { (a, b) };
            if rank(&a) < 3 && contains(&b, &a) {
                return Err(format!(
                    "the equality '{} ~ {}' is circular",
                    display_ty(&a),
                    display_ty(&b)
                ));
            }
            if let Ty::Var(v) = a {
                if is_new(&v) {
                    self.subst[v as usize] = Some(b);
                } else {
                    self.has_assumed_vars = true;
                    self.assume(Rule::Var(v, b), Some(outer));
                }
                continue;
            }
            if let Some((family, args)) = self.family_app(&a) {
                let mut vs = Vec::new();
                a.vars(&mut vs);
                b.vars(&mut vs);
                let closed = (!vs.iter().all(is_new)).then_some(outer);
                let args = args.into_iter().cloned().collect();
                self.assume(Rule::Family(family.to_owned(), args, b), closed);
                continue;
            }
            match (a, b) {
                (Ty::App(f, x), Ty::App(g, y)) => todo.extend([(*x, *y), (*f, *g)]),
                (a, b) => {
                    return Err(format!(
                        "the types '{}' and '{}' of an equality can never be equal",
                        display_ty(&a),
                        display_ty(&b)
                    ));
                }
            }
        }
        Ok(())
    }

    /// Adds a rule. One about types that only the current scope has is true everywhere, and
    /// `closed` is nothing. Otherwise it is the level of the types from outside.
    fn assume(&mut self, rule: Rule, closed: Option<u32>) {
        let scope = if closed.is_some() {
            self.has_closed_scopes = true;
            self.given_scope
        } else {
            0
        };
        let scope = &mut self.given_scopes[scope];
        scope.rules.push(rule);
        scope.closed = scope.closed.max(closed);
    }

    /// Checks the equalities that the declaration `node` has as constraints.
    pub(super) fn check_equalities(&self, node: &CstNode, equalities: &[(Ty, Ty)]) -> R<()> {
        for (a, b) in equalities {
            let is_left =
                |t: &Ty| matches!(t, Ty::Gen(_) | Ty::Var(_)) || self.family_app(t).is_some();
            let e = if a != b && ((is_left(a) && contains(b, a)) || (is_left(b) && contains(a, b)))
            {
                "is circular"
            } else if is_left(a) || is_left(b) {
                continue;
            } else {
                "needs a type variable or a type family on one side"
            };
            let e = format!("the equality '{} ~ {}' {e}", display_ty(a), display_ty(b));
            return Err(at_place(place(node), &e));
        }
        Ok(())
    }

    /// The variables of `s` that its type decides, also through its equalities and functional
    /// dependencies. The arguments of a type family do not follow from the type that it stands
    /// for.
    pub(super) fn decided_vars(&self, s: &Scheme) -> BTreeSet<u32> {
        fn add(inf: &Infer, t: &Ty, out: &mut BTreeSet<u32>) {
            if inf.family_app(t).is_some() {
                return;
            }
            match t {
                Ty::Gen(i) => {
                    out.insert(*i);
                }
                Ty::App(f, a) => {
                    add(inf, f, out);
                    add(inf, a, out);
                }
                Ty::Forall(q) => q.types().for_each(|t| add(inf, t, out)),
                _ => {}
            }
        }
        let mut out = BTreeSet::new();
        add(self, &s.ty, &mut out);
        loop {
            let before = out.len();
            for (a, b) in &s.equalities {
                for (a, b) in [(a, b), (b, a)] {
                    if (0..s.ngen).all(|i| out.contains(&i) || !has_gen(a, i)) {
                        add(self, b, &mut out);
                    }
                }
            }
            self.add_dependent_vars(s, &mut out);
            if out.len() == before {
                return out;
            }
        }
    }

    /// The type family of the type or the equalities of `s` that has a variable which the type
    /// does not decide.
    pub(super) fn ambiguous_family(&self, s: &Scheme, decided: &BTreeSet<u32>) -> Option<Ty> {
        let open = |t: &Ty| (0..s.ngen).any(|i| !decided.contains(&i) && has_gen(t, i));
        std::iter::once(&s.ty)
            .chain(s.equalities.iter().flat_map(|(a, b)| [a, b]))
            .filter(|t| open(t))
            .find_map(|t| self.family_in(t))
    }

    /// Registers the type families that `decls` and their classes declare.
    pub(super) fn declare_families(&mut self, decls: &[&CstNode]) -> R<()> {
        for td in decls {
            if let Some(sig) = td
                .child_rule("DataDecl")
                .and_then(|d| d.child_rule("KindSig"))
            {
                check_lifted(sig)?;
            }
            if let Some(fd) = td.child_rule("FamilyDecl") {
                // `type T :: K` is only the kind of a type.
                let is_kind =
                    fd.child_rule("KindSig").is_some() && fd.child_rule("TyParam").is_none();
                if is_kind && !fd.has_token("family") {
                    check_kind_signature(fd, decls)?;
                    continue;
                }
                if !fd.has_token("family") {
                    return Err(format!(
                        "{}'type {}' needs '=' and a type",
                        at_place(place(fd), ""),
                        text(fd.child_rule("ConId").ok_or("bad type family")?)
                    ));
                }
                self.declare_family(fd, None)?;
            }
            let Some(cb) = td
                .child_rule("ClassDecl")
                .and_then(|cd| cd.child_rule("ClassBody"))
            else {
                continue;
            };
            let class = format!(
                "{}.{}",
                self.module,
                cb.child_rule("ConId").map(text).ok_or("bad class")?
            );
            let params = param_names(cb);
            for td in cb
                .child_rule("BlockAfter")
                .map(|ba| ba.child_rules("TopDecl"))
                .unwrap_or_default()
            {
                if let Some(fd) = td.child_rule("FamilyDecl") {
                    self.declare_family(fd, Some((&class, &params)))?;
                } else if let Some(d) = ["TypeDecl", "FamilyInst"]
                    .iter()
                    .find_map(|k| td.child_rule(k))
                {
                    return Err(at_place(
                        place(d),
                        "a default for an associated type is not supported (ADR 0183)",
                    ));
                }
                no_data_family(td)?;
            }
        }
        Ok(())
    }

    fn declare_family(&mut self, fd: &CstNode, class: Option<(&str, &[String])>) -> R<()> {
        let name = fd.child_rule("ConId").map(text).ok_or("bad type family")?;
        let unsupported = if fd.child_rule("Injectivity").is_some() {
            Some("the injectivity annotation of")
        } else if fd.child_rule("ClosedFamily").is_some() {
            Some("the closed")
        } else {
            None
        };
        if let Some(what) = unsupported {
            let e = format!("{what} type family '{name}' is not supported (ADR 0183)");
            return Err(at_place(place(fd), &e));
        }
        let params = param_names(fd);
        let class = match class {
            None => None,
            Some((class, of_class)) => {
                let numbers: Vec<Option<usize>> = params
                    .iter()
                    .map(|p| of_class.iter().position(|c| c == p))
                    .collect();
                if numbers.iter().all(Option::is_none) && !of_class.is_empty() {
                    let e = format!("the associated type '{name}' has no variable of its class");
                    return Err(at_place(place(fd), &e));
                }
                Some((class.to_owned(), numbers))
            }
        };
        let qual = format!("{}.{name}", self.module);
        let entity = TypeEntity::Family {
            qual: qual.clone(),
            arity: params.len(),
            class: class.as_ref().map(|(c, _)| c.clone()),
        };
        self.scope.add_type(qual.clone(), entity.clone());
        self.scope.add_type(name.clone(), entity);
        let info = FamilyInfo {
            arity: params.len(),
            class,
        };
        if self.families.insert(qual, info).is_some() {
            return Err(format!("type '{name}' is defined twice"));
        }
        Ok(())
    }

    /// Registers the type instances of `decls` and of their class instances.
    pub(super) fn declare_family_instances(&mut self, decls: &[&CstNode]) -> R<()> {
        for td in decls {
            if let Some(fi) = td.child_rule("FamilyInst") {
                if !fi.has_token("instance") {
                    return Err(at_place(
                        place(fi),
                        "the parameters of a type synonym must be variables",
                    ));
                }
                self.declare_family_instance(fi, None)?;
            }
            no_data_family(td)?;
            let Some(ib) = td
                .child_rule("InstanceDecl")
                .and_then(|d| d.child_rule("InstBody"))
            else {
                continue;
            };
            for td in ib
                .child_rule("BlockAfter")
                .map(|ba| ba.child_rules("TopDecl"))
                .unwrap_or_default()
            {
                if let Some(fi) = td.child_rule("FamilyInst").or(td.child_rule("TypeDecl")) {
                    self.declare_family_instance(fi, Some(ib))?;
                }
                no_data_family(td)?;
            }
        }
        Ok(())
    }

    /// `type instance F t = r`, or `type F t = r` in the class instance `ib`.
    fn declare_family_instance(&mut self, fi: &CstNode, ib: Option<&CstNode>) -> R<()> {
        let at = |e: String| at_place(place(fi), &e);
        let counter = std::cell::Cell::new(0u32);
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: true,
            vars: BTreeMap::new(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        // The left side is a `TypeApp`, or a name and `TyParam`s where it looks like a synonym.
        let (name, args) = if let Some(ta) = fi.child_rule("TypeApp") {
            let atoms = ta.child_rules("TypeAtom");
            let (first, rest) = atoms.split_first().ok_or("bad type instance")?;
            let args = rest
                .iter()
                .map(|a| conv.type_atom(a))
                .collect::<R<Vec<_>>>()?;
            (text(first), args)
        } else {
            let args = param_names(fi)
                .iter()
                // The parser reads a capital letter there, too.
                .map(|v| match is_conname(v) {
                    true => conv.con_app(v, Vec::new()),
                    false => conv.var(v),
                })
                .collect::<R<_>>()?;
            (fi.child_rule("ConId").map(text).unwrap_or_default(), args)
        };
        // An associated type is one of the class, however it is imported.
        let associated = match ib.and_then(|ib| ib.child_rule("QConId")) {
            Some(c) => self.associated_types(&self.lookup_class(&text(c))?),
            None => Vec::new(),
        };
        let associated = associated.into_iter().find(|(n, _)| *n == name);
        let family = match associated.map_or_else(|| self.lookup_type(&name), |(_, t)| Ok(t))? {
            TypeEntity::Family { qual, .. } => qual,
            _ => return Err(at(format!("'{name}' is not a type family"))),
        };
        let info = &self.families[&family];
        if args.len() != info.arity {
            return Err(at(format!(
                "the type family '{name}' takes {} arguments, but its instance gives {}",
                info.arity,
                args.len()
            )));
        }
        self.check_no_family(&args, "a type instance").map_err(at)?;
        if let Some(ib) = ib {
            let class =
                self.lookup_class(&ib.child_rule("QConId").map(text).unwrap_or_default())?;
            let Some((_, numbers)) = info.class.as_ref().filter(|(c, _)| *c == class) else {
                return Err(at(format!(
                    "'{name}' is not an associated type of the class"
                )));
            };
            let heads = ib
                .child_rules("TypeAtom")
                .iter()
                .map(|a| conv.type_atom(a))
                .collect::<R<Vec<_>>>()?;
            let differs =
                |(n, t): (&Option<usize>, &Ty)| n.is_some_and(|n| heads.get(n) != Some(t));
            if numbers.iter().zip(&args).any(differs) {
                return Err(at(format!(
                    "the arguments of '{name}' must be the types of the instance"
                )));
            }
        }
        conv.allow_new = false;
        conv.wild = false;
        // At the depth of an argument, a `forall` would be a type of its own.
        conv.depth = 1;
        let (_, result) = conv
            .type_expr(fi.child_rule("TypeExpr").ok_or("bad type instance")?)
            .map_err(at)?;
        conv.no_quantified(std::slice::from_ref(&result))
            .map_err(at)?;
        drop(conv);
        let known = self
            .prog
            .family_instances
            .get(&family)
            .into_iter()
            .flatten();
        let own = self
            .own_family_instances
            .iter()
            .filter(|i| i.family == family);
        // The variables of the two are different.
        let as_vars: Vec<Ty> = args.iter().map(|t| t.map_gen(&Ty::Var)).collect();
        if let Some(other) = known
            .chain(own)
            .find(|i| could_match(&i.args, &as_vars, &|_| true))
        {
            let shown = |args: &[Ty]| display_ty(&tapps(tcon(&family), args.to_vec()));
            return Err(at(format!(
                "the type instances '{}' and '{}' overlap",
                shown(&other.args),
                shown(&args)
            )));
        }
        self.own_family_instances.push(HaskellFamilyInstance {
            family,
            ngen: counter.get(),
            args,
            result,
        });
        Ok(())
    }

    /// The associated types of the class `class` that are in scope, by their unqualified names.
    pub(super) fn associated_types(&self, class: &str) -> Vec<(String, TypeEntity)> {
        if self.families.is_empty() {
            return Vec::new();
        }
        let mut out = BTreeMap::new();
        for t in self.scope.types.values().flatten() {
            if let TypeEntity::Family {
                qual,
                class: Some(c),
                ..
            } = t
                && c == class
            {
                out.insert(super::base_of(qual).to_owned(), t.clone());
            }
        }
        out.into_iter().collect()
    }

    /// A constraint whose place in the source is `place`.
    pub(super) fn want_at(&mut self, place: Place, pred: Pred) -> usize {
        let id = self.new_evidence(pred, None);
        self.wanted.push(Wanted {
            id,
            level: self.level,
            scope: self.given_scope,
            root: id,
            depth: 0,
            place,
        });
        id
    }
}

fn contains(t: &Ty, part: &Ty) -> bool {
    t == part
        || match t {
            Ty::App(f, a) => contains(f, part) || contains(a, part),
            Ty::Forall(q) => q.types().any(|t| contains(t, part)),
            _ => false,
        }
}

/// The names of the `TyParam`s of `n`.
fn param_names(n: &CstNode) -> Vec<String> {
    forall_vars(n)
}

/// A `data` type of the kind `sig` needs a lazy value to be possible, which `UnliftedDatatypes`
/// takes away.
fn check_lifted(sig: &CstNode) -> R<()> {
    let Some(result) = sig
        .child_rule("TypeExpr")
        .and_then(|t| t.child_rules("TypeApp").pop())
    else {
        return Ok(());
    };
    let head = result.child_rules("TypeAtom").first().map(|a| text(a));
    match head.as_deref().map(base_of) {
        Some("UnliftedType" | "TYPE") => Err(at_place(
            place(sig),
            "unlifted data types are not supported (ADR 0183)",
        )),
        _ => Ok(()),
    }
}

/// `type T :: K` needs a declaration of `T` in the module.
fn check_kind_signature(sig: &CstNode, decls: &[&CstNode]) -> R<()> {
    let name = sig.child_rule("ConId").map(text).unwrap_or_default();
    let declares = |td: &CstNode| {
        let d = [
            "DataDecl",
            "NewtypeDecl",
            "TypeDecl",
            "FamilyDecl",
            "ClassDecl",
        ]
        .iter()
        .find_map(|k| td.child_rule(k))?;
        let d = d.child_rule("ClassBody").unwrap_or(d);
        let is_kind = d.kind == "FamilyDecl" && !d.has_token("family");
        d.child_rule("ConId").filter(|_| !is_kind).map(text)
    };
    if let Some(td) = decls.iter().find(|td| declares(td).as_ref() == Some(&name)) {
        return match (td.child_rule("DataDecl"), sig.child_rule("KindSig")) {
            (Some(_), Some(kind)) => check_lifted(kind),
            _ => Ok(()),
        };
    }
    let e = format!("the kind signature for '{name}' lacks an accompanying declaration");
    Err(at_place(place(sig), &e))
}

fn no_data_family(td: &CstNode) -> R<()> {
    match td.child_rule("DataFamily") {
        Some(d) => Err(at_place(
            place(d),
            "data families are not supported (ADR 0183)",
        )),
        None => Ok(()),
    }
}
