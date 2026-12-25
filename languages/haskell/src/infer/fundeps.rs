//! Functional dependencies (ADR 0210).

use super::{
    Infer, Place, R, Wanted, at_place, could_match, display_constraint, display_pred, display_ty,
    has_gen, match_head, match_heads, place, text,
};
use crate::types::{ClassInfo, FunDep, InstInfo, Pred, Scheme, Ty, class_display, tapps, tcon};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// A constraint that the solver could not solve, with its undecided variables. The error is
/// that of a constraint that no other type for them solves.
pub(super) struct Stuck {
    pub wanted: Wanted,
    pub pred: Pred,
    pub flex: Vec<u32>,
    pub error: Option<String>,
}

/// Two types that the dependency `dep` of `class` makes equal, for the constraint `wanted`.
struct Equation {
    wanted: Wanted,
    known: Ty,
    found: Ty,
    class: String,
    dep: usize,
}

/// The types of the parameters `indices`.
fn at(args: &[Ty], indices: &[u32]) -> Vec<Ty> {
    indices.iter().map(|i| args[*i as usize].clone()).collect()
}

/// The `Gen` and the undecided variables of `t`.
fn open_parts(t: &Ty, out: &mut BTreeSet<Ty>) {
    match t {
        Ty::Gen(_) | Ty::Var(_) => {
            out.insert(t.clone());
        }
        Ty::App(f, a) => {
            open_parts(f, out);
            open_parts(a, out);
        }
        Ty::Forall(q) => q.types().for_each(|t| open_parts(t, out)),
        Ty::Con(_) | Ty::Bound(..) => {}
    }
}

fn parts_of<'a>(ts: impl IntoIterator<Item = &'a Ty>) -> BTreeSet<Ty> {
    let mut out = BTreeSet::new();
    for t in ts {
        open_parts(t, &mut out);
    }
    out
}

/// The types that the instance with `heads` gives to the arguments on the right of `dep`, with
/// the types for the variables of `heads` that the arguments on the left decide. `None` if the
/// left does not match, or if the right already has those types.
pub(crate) fn improvement(dep: &FunDep, heads: &[Ty], args: &[Ty]) -> Option<BTreeMap<u32, Ty>> {
    let mut sub = BTreeMap::new();
    if !match_heads(&at(heads, &dep.lhs), &at(args, &dep.lhs), &mut sub) {
        return None;
    }
    let known = sub.clone();
    let same = dep
        .rhs
        .iter()
        .all(|i| match_head(&heads[*i as usize], &args[*i as usize], &mut sub));
    (!same).then_some(known)
}

/// The first constraint of `s` with a type variable that is not in `decided`.
pub(super) fn undecided<'a>(s: &'a Scheme, decided: &BTreeSet<u32>) -> Option<&'a Pred> {
    s.preds.iter().find(|p| {
        (0..s.ngen).any(|i| !decided.contains(&i) && p.args.iter().any(|t| has_gen(t, i)))
    })
}

/// Whether the dependency makes two instances with these heads impossible together.
fn conflict(dep: &FunDep, a: &[Ty], b: &[Ty]) -> bool {
    // `could_match` tells the variables of the two apart by their constructors.
    let b: Vec<Ty> = b.iter().map(|t| t.map_gen(&Ty::Var)).collect();
    let agree = |indices: &[u32]| could_match(&at(a, indices), &at(&b, indices), &|_| true);
    agree(&dep.lhs) && !agree(&[dep.lhs.as_slice(), &dep.rhs].concat())
}

fn display_dep(ci: &ClassInfo, dep: &FunDep) -> String {
    let names = |indices: &[u32]| {
        indices
            .iter()
            .map(|i| ci.param_names[*i as usize].as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!("{} -> {}", names(&dep.lhs), names(&dep.rhs))
        .trim()
        .to_owned()
}

/// The dependencies of the class declaration `cb` with the parameters `params`.
pub(super) fn declared_fundeps(cb: &CstNode, class: &str, params: &[String]) -> R<Vec<FunDep>> {
    cb.child_rules("FunDep")
        .into_iter()
        .map(|fd| {
            let mut dep = FunDep {
                lhs: Vec::new(),
                rhs: Vec::new(),
            };
            let mut right = false;
            for c in &fd.children {
                if c.is_token {
                    right |= c.text.trim() == "->";
                } else if c.kind == "VarId" {
                    let name = text(c);
                    let i = params.iter().position(|p| *p == name).ok_or_else(|| {
                        let e =
                            format!("type variable '{name}' is not a parameter of class '{class}'");
                        at_place(place(fd), &e)
                    })?;
                    let side = if right { &mut dep.rhs } else { &mut dep.lhs };
                    side.push(i as u32);
                }
            }
            Ok(dep)
        })
        .collect()
}

/// The classes that have a dependency or a superclass that leads to one.
pub(crate) fn dependent_classes<'a>(
    classes: impl Iterator<Item = &'a ClassInfo> + Clone,
) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = classes
        .clone()
        .filter(|c| !c.fundeps.is_empty())
        .map(|c| c.name.clone())
        .collect();
    let mut before = 0;
    while out.len() > before {
        before = out.len();
        let more: Vec<String> = classes
            .clone()
            .filter(|c| !out.contains(&c.name) && c.supers.iter().any(|s| out.contains(&s.class)))
            .map(|c| c.name.clone())
            .collect();
        out.extend(more);
    }
    out
}

impl Infer<'_> {
    pub(super) fn find_dependent_classes(&mut self) {
        let classes = self.prog.classes.values().chain(self.new_classes.values());
        self.dependent_classes = dependent_classes(classes);
    }

    /// `p` and its superclasses, those with dependencies.
    fn dependent_preds(&self, p: &Pred) -> Vec<Pred> {
        let mut todo = vec![p.clone()];
        let mut i = 0;
        while i < todo.len() {
            if let Ok(ci) = self.class_info(&todo[i].class) {
                for s in &ci.supers {
                    let s = s.map(|t| t.map_gen(&|g| todo[i].args[g as usize].clone()));
                    if self.dependent_classes.contains(&s.class) && !todo.contains(&s) {
                        todo.push(s);
                    }
                }
            }
            i += 1;
        }
        todo.retain(|p| !self.fundeps(&p.class).is_empty());
        todo
    }

    fn fundeps(&self, class: &str) -> &[FunDep] {
        self.class_info(class).map_or(&[], |c| &c.fundeps)
    }

    /// The `Gen` and the undecided variables of `t` that `t` decides: those that are not in an
    /// argument of a type family.
    fn decided_parts(&self, t: &Ty, out: &mut BTreeSet<Ty>) {
        match t {
            _ if self.family_app(t).is_some() => {}
            Ty::App(f, a) => {
                self.decided_parts(f, out);
                self.decided_parts(a, out);
            }
            t => open_parts(t, out),
        }
    }

    /// Adds to `known` the variables of `preds` that the dependencies decide from it.
    fn add_determined(&self, known: &mut BTreeSet<Ty>, preds: &[Pred]) {
        let preds: Vec<Pred> = preds
            .iter()
            .filter(|p| self.dependent_classes.contains(&p.class))
            .flat_map(|p| self.dependent_preds(p))
            .collect();
        let mut before = usize::MAX;
        while known.len() != before {
            before = known.len();
            for p in &preds {
                for dep in self.fundeps(&p.class) {
                    if parts_of(&at(&p.args, &dep.lhs)).is_subset(known) {
                        for t in at(&p.args, &dep.rhs) {
                            self.decided_parts(&t, known);
                        }
                    }
                }
            }
        }
    }

    /// Adds to `known` the variables of `s` that the dependencies of its constraints decide.
    pub(super) fn add_dependent_vars(&self, s: &Scheme, known: &mut BTreeSet<u32>) {
        if !s
            .preds
            .iter()
            .any(|p| self.dependent_classes.contains(&p.class))
        {
            return;
        }
        // The variables of a signature around the type are decided there.
        let from_outside = parts_of(s.preds.iter().flat_map(|p| &p.args))
            .into_iter()
            .filter(|t| matches!(t, Ty::Var(_)));
        let mut parts: BTreeSet<Ty> = known.iter().copied().map(Ty::Gen).collect();
        parts.extend(from_outside);
        self.add_determined(&mut parts, &s.preds);
        known.extend(parts.iter().filter_map(|t| match t {
            Ty::Gen(i) => Some(*i),
            _ => None,
        }));
    }

    /// The variables that the dependencies decide from variables that are not generalized are
    /// not generalized either.
    pub(super) fn keep_determined(
        &mut self,
        stuck: &[Stuck],
        level: u32,
        quantify: &mut Vec<u32>,
        allow_params: bool,
    ) {
        let mut known = BTreeSet::new();
        for s in stuck {
            let kept = !allow_params && s.flex.iter().any(|v| quantify.contains(v));
            known.extend(parts_of(&s.pred.args).into_iter().filter(|t| match t {
                Ty::Var(v) => kept || self.rigid[*v as usize] || self.levels[*v as usize] <= level,
                _ => true,
            }));
        }
        let preds: Vec<Pred> = stuck.iter().map(|s| s.pred.clone()).collect();
        self.add_determined(&mut known, &preds);
        for t in &known {
            if let Ty::Var(v) = t
                && !self.rigid[*v as usize]
            {
                let l = &mut self.levels[*v as usize];
                *l = level.min(*l);
            }
        }
        quantify.retain(|v| !known.contains(&Ty::Var(*v)));
    }

    /// Decides type variables of the constraints `stuck` by dependencies: from the assumptions
    /// and the other waiting constraints, or else from the instances. All equations come from
    /// the same state, so the order of the constraints and of the instances does not matter.
    pub(super) fn improve(&mut self, stuck: &[Stuck]) -> bool {
        let wanted: Vec<(Wanted, Pred)> = stuck
            .iter()
            .filter(|s| self.dependent_classes.contains(&s.pred.class))
            .flat_map(|s| {
                let preds = self.dependent_preds(&s.pred);
                preds.into_iter().map(|p| (s.wanted, p))
            })
            .collect();
        let equations = self.equations_of_context(&wanted);
        if self.unify_all(equations) {
            return true;
        }
        let equations = self.equations_of_instances(&wanted);
        self.unify_all(equations)
    }

    fn equations_of_context(&self, wanted: &[(Wanted, Pred)]) -> Vec<Equation> {
        let held: Vec<(usize, Pred)> = self
            .wanted
            .iter()
            .filter(|w| !self.failed.contains_key(&w.root))
            .filter(|w| {
                self.dependent_classes
                    .contains(&self.evidence[w.id].pred.class)
            })
            .flat_map(|w| {
                let p = self.zonk_pred(&self.evidence[w.id].pred);
                let preds = self.dependent_preds(&p);
                preds.into_iter().map(|p| (w.scope, p))
            })
            .collect();
        // By class, dependency and arguments on the left: one constraint of each scope. The
        // others of the scope become equal to it.
        type Left = (String, usize, Vec<Ty>);
        let mut first: BTreeMap<Left, BTreeMap<usize, &Pred>> = BTreeMap::new();
        let all = held.iter().map(|(s, p)| (*s, p));
        for (scope, p) in all.chain(wanted.iter().map(|(w, p)| (w.scope, p))) {
            for (i, dep) in self.fundeps(&p.class).iter().enumerate() {
                let left = (p.class.clone(), i, at(&p.args, &dep.lhs));
                first.entry(left).or_default().entry(scope).or_insert(p);
            }
        }
        let mut out = Vec::new();
        for (w, p) in wanted {
            let mut givens: Vec<Pred> = self
                .givens_of(w.scope)
                .filter(|g| g.pred.class == p.class)
                .map(|g| self.zonk_pred(&g.pred))
                .collect();
            for (i, dep) in self.fundeps(&p.class).iter().enumerate() {
                let left = (p.class.clone(), i, at(&p.args, &dep.lhs));
                givens.retain(|g| g.args != p.args);
                let given = givens.iter().filter(|g| at(&g.args, &dep.lhs) == left.2);
                let scopes = std::iter::successors(Some(w.scope), |s| self.given_scopes[*s].parent);
                let others = scopes.filter_map(|s| first.get(&left)?.get(&s).copied());
                for q in given.chain(others) {
                    for r in &dep.rhs {
                        let (known, found) = (&q.args[*r as usize], &p.args[*r as usize]);
                        if known != found {
                            out.push(Equation {
                                wanted: *w,
                                known: known.clone(),
                                found: found.clone(),
                                class: p.class.clone(),
                                dep: i,
                            });
                        }
                    }
                }
            }
        }
        out
    }

    fn equations_of_instances(&mut self, wanted: &[(Wanted, Pred)]) -> Vec<Equation> {
        let mut out = Vec::new();
        for (w, p) in wanted {
            let deps = self.fundeps(&p.class).to_vec();
            let ids: Vec<usize> = self.instances_of(&p.class).collect();
            for id in ids {
                for (i, dep) in deps.iter().enumerate() {
                    let heads = &self.instance(id).heads;
                    let Some(mut sub) = improvement(dep, heads, &p.args) else {
                        continue;
                    };
                    let right = at(heads, &dep.rhs);
                    for t in parts_of(&right) {
                        if let Ty::Gen(g) = t {
                            sub.entry(g).or_insert_with(|| self.fresh_at(w.level));
                        }
                    }
                    for (known, r) in right.iter().zip(&dep.rhs) {
                        out.push(Equation {
                            wanted: *w,
                            known: known.map_gen(&|g| sub[&g].clone()),
                            found: p.args[*r as usize].clone(),
                            class: p.class.clone(),
                            dep: i,
                        });
                    }
                }
            }
        }
        out
    }

    /// Makes the types of the equations equal. `false` if that decided nothing: they already
    /// were, or what is left waits for a type family.
    fn unify_all(&mut self, equations: Vec<Equation>) -> bool {
        let here = self.given_scope;
        let mut changed = BTreeSet::new();
        for e in equations {
            self.given_scope = e.wanted.scope;
            let (known, found) = (self.zonk(&e.known), self.zonk(&e.found));
            if known == found {
                continue;
            }
            let unified = self.unify_types(&known, &found);
            // The constraint stays, so the equation comes again when a family has its type.
            self.stuck.clear();
            if unified.is_err() {
                let dep = self
                    .class_info(&e.class)
                    .map(|ci| display_dep(ci, &ci.fundeps[e.dep]))
                    .unwrap_or_default();
                let e_text = format!(
                    "type mismatch: {} vs {} (functional dependency '{dep}' of class '{}')",
                    display_ty(&known),
                    display_ty(&found),
                    class_display(&e.class)
                );
                self.fail(&e.wanted, e_text);
            }
            if unified.is_err() || self.zonk(&known) != known || self.zonk(&found) != found {
                changed.insert(e.wanted.root);
            }
        }
        self.given_scope = here;
        for root in &changed {
            *self.led_to.entry(*root).or_default() += 1;
        }
        !changed.is_empty()
    }

    /// Checks the variables of the instance `inst` against its class, and the instance against
    /// the ones that its module sees.
    pub(super) fn check_instance_fundeps(&self, inst: &InstInfo, here: Place) -> R<()> {
        let shown = display_constraint(&inst.class, &inst.heads);
        // A type with the types `tys`, with the context of the instance.
        let scheme = |tys: Vec<Ty>| Scheme {
            ngen: inst.ngen,
            preds: inst.context.clone(),
            equalities: inst.equalities.clone(),
            ty: tapps(tcon("instance"), tys),
        };
        let whole = scheme(inst.heads.clone());
        if !self.extensions.is_on("AllowAmbiguousTypes")
            && let Some(p) = undecided(&whole, &self.decided_vars(&whole))
        {
            let e = format!(
                "ambiguous type variable: the head of instance '{shown}' does not decide the types in '{}'",
                display_pred(p)
            );
            return Err(at_place(here, &e));
        }
        let ci = self.class_info(&inst.class)?;
        for dep in &ci.fundeps {
            let left = parts_of(&at(&inst.heads, &dep.lhs));
            let right = parts_of(&at(&inst.heads, &dep.rhs));
            let liberal = self.decided_vars(&scheme(at(&inst.heads, &dep.lhs)));
            let liberal: BTreeSet<Ty> = liberal.into_iter().map(Ty::Gen).collect();
            // GHC takes the instances derived through a newtype without the extension.
            let undecidable = inst.via.is_some() || self.extensions.is_on("UndecidableInstances");
            let known = if undecidable { &liberal } else { &left };
            if let Some(v) = right.difference(known).next() {
                let hint = if right.is_subset(&liberal) {
                    "; the context does, with 'UndecidableInstances'"
                } else {
                    ""
                };
                let e = format!(
                    "instance '{shown}' does not determine '{}' (functional dependency '{}'){hint}",
                    display_ty(v),
                    display_dep(ci, dep)
                );
                return Err(at_place(here, &e));
            }
        }
        if ci.fundeps.is_empty() {
            return Ok(());
        }
        let visible = self.visible_modules();
        for id in self.instances_of(&inst.class) {
            let other = self.instance(id);
            if !visible.contains(other.module.as_str()) {
                continue;
            }
            if let Some(dep) = ci
                .fundeps
                .iter()
                .find(|d| conflict(d, &other.heads, &inst.heads))
            {
                let e = format!(
                    "functional dependency '{}' of class '{}' conflicts between instances: {}, {shown}",
                    display_dep(ci, dep),
                    class_display(&inst.class),
                    display_constraint(&other.class, &other.heads),
                );
                let own = id.checked_sub(self.prog.instances.len());
                return Err(at_place(own.map_or(here, |i| self.instance_places[i]), &e));
            }
        }
        Ok(())
    }

    /// The modules that this module imports, also through others, and itself.
    fn visible_modules(&self) -> BTreeSet<&str> {
        let mut seen = BTreeSet::from([self.module.as_str()]);
        let mut todo: Vec<&str> = self.imports.iter().map(String::as_str).collect();
        while let Some(m) = todo.pop() {
            if seen.insert(m)
                && let Some(more) = self.prog.imports.get(m)
            {
                todo.extend(more.iter().map(String::as_str));
            }
        }
        seen
    }
}
