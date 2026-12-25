//! The search of `HaskellInterface::resolve_instance` (ADR 0166, ADR 0210).

use crate::infer::families::{family_result, head_and_args};
use crate::infer::fundeps::improvement;
use crate::infer::{Candidate, Choice, choose_instance, instance_context};
use crate::program::{HaskellDict, HaskellInstanceSig, HaskellInterface};
use crate::types::{Pred, Ty, tapp};

/// How many contexts below the constraint `resolve_instance` follows.
const MAX_INSTANCE_DEPTH: usize = 64;

/// How many type nodes `resolve_instance` matches. Contexts that repeat or double a type
/// variable grow exponentially within `MAX_INSTANCE_DEPTH`.
const MAX_INSTANCE_WORK: usize = 1 << 18;

pub(crate) enum Unresolved {
    NoInstance(Pred),
    Overlapping(Pred),
    Limit,
}

/// A constraint, and the instance chosen for it with the constraints of its context.
struct Goal<'a> {
    pred: Pred,
    depth: usize,
    chosen: Option<(&'a HaskellInstanceSig, Vec<usize>)>,
}

/// Chooses the same instances as type inference. The type variables that only a context has are
/// decided by functional dependencies, so the constraints with undecided ones wait.
pub(crate) struct Resolver<'a> {
    iface: &'a HaskellInterface,
    goals: Vec<Goal<'a>>,
    /// The equalities of the instances that are not solved yet, each with the goal of the
    /// instance.
    equalities: Vec<(usize, Ty, Ty)>,
    subst: Vec<Option<Ty>>,
    work: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(iface: &'a HaskellInterface) -> Self {
        Resolver {
            iface,
            goals: Vec::new(),
            equalities: Vec::new(),
            subst: Vec::new(),
            work: MAX_INSTANCE_WORK,
        }
    }

    /// The dictionary for `wanted`. `chosen` gets the constraints and their instances, parents
    /// first, in the order of the contexts.
    pub fn resolve(
        mut self,
        wanted: Pred,
        chosen: &mut Vec<(Pred, &'a HaskellInstanceSig)>,
    ) -> Result<HaskellDict, Unresolved> {
        let mut todo = vec![self.add_goal(wanted, 0)];
        let mut waiting = Vec::new();
        loop {
            while let Some(goal) = todo.pop() {
                match self.solve(goal)? {
                    Some(context) => todo.extend(context.into_iter().rev()),
                    None => waiting.push(goal),
                }
            }
            let decided = self.solve_equalities()?;
            let open = self.equalities.first().map(|(goal, ..)| goal);
            let Some(first) = waiting.first().or(open).copied() else {
                return Ok(self.dict(0, chosen));
            };
            if !decided && !self.improve(&waiting)? {
                return Err(Unresolved::NoInstance(self.shown(first)));
            }
            todo.extend(waiting.drain(..).rev());
        }
    }

    fn add_goal(&mut self, pred: Pred, depth: usize) -> usize {
        self.goals.push(Goal {
            pred,
            depth,
            chosen: None,
        });
        self.goals.len() - 1
    }

    /// The constraint of `goal`, with its undecided variables as `Gen`.
    fn shown(&self, goal: usize) -> Pred {
        fn go(t: &Ty) -> Ty {
            match t {
                Ty::Var(v) => Ty::Gen(*v),
                Ty::App(f, a) => Ty::App(Box::new(go(f)), Box::new(go(a))),
                t => t.clone(),
            }
        }
        self.goals[goal].pred.map(|t| go(&self.zonk(t)))
    }

    /// Chooses the instance for `goal`, and returns the constraints of its context. `None` if
    /// that has to wait for type variables.
    fn solve(&mut self, goal: usize) -> Result<Option<Vec<usize>>, Unresolved> {
        let depth = self.goals[goal].depth;
        if depth > MAX_INSTANCE_DEPTH {
            return Err(Unresolved::Limit);
        }
        let p = self.reduced(&self.goals[goal].pred.clone())?;
        self.spend(&p)?;
        let open = !p.args.iter().all(is_closed);
        if open && p.args.iter().any(|t| self.has_family(t)) {
            return Ok(None);
        }
        let table = &self.iface.instance_table;
        let candidates = table
            .iter()
            .enumerate()
            .filter(|(_, i)| i.class == p.class)
            .map(|(id, i)| Candidate {
                id,
                heads: &i.heads,
                overlap: i.overlap,
            })
            .collect::<Vec<_>>();
        match choose_instance(&candidates, &p.args, open) {
            Choice::One(id, mut sub) => {
                let inst = &table[id];
                for g in 0..inst.ngen {
                    sub.entry(g).or_insert_with(|| fresh(&mut self.subst));
                }
                let context: Vec<usize> = instance_context(&inst.context, &sub)
                    .into_iter()
                    .map(|c| self.add_goal(c, depth + 1))
                    .collect();
                for (a, b) in &inst.equalities {
                    let at = |t: &Ty| t.map_gen(&|g| sub[&g].clone());
                    self.equalities.push((goal, at(a), at(b)));
                }
                self.goals[goal].chosen = Some((inst, context.clone()));
                self.goals[goal].pred = p;
                Ok(Some(context))
            }
            Choice::Overlapping(_) => Err(Unresolved::Overlapping(self.shown(goal))),
            Choice::None | Choice::Later if open => Ok(None),
            Choice::None | Choice::Later => Err(Unresolved::NoInstance(p)),
        }
    }

    /// `p` with the types of its variables and the results of its type families.
    fn reduced(&mut self, p: &Pred) -> Result<Pred, Unresolved> {
        let args = p.args.iter().map(|t| self.reduce(t));
        Ok(Pred {
            class: p.class.clone(),
            args: args.collect::<Result<_, _>>()?,
        })
    }

    fn reduce(&mut self, t: &Ty) -> Result<Ty, Unresolved> {
        let t = self.zonk(t);
        if self.iface.family_instances.is_empty() {
            return Ok(t);
        }
        self.reduce_families(&t)
    }

    /// `t` with the results of its type families.
    fn reduce_families(&mut self, t: &Ty) -> Result<Ty, Unresolved> {
        self.work = self.work.checked_sub(1).ok_or(Unresolved::Limit)?;
        let t = match t {
            Ty::App(f, a) => tapp(self.reduce_families(f)?, self.reduce_families(a)?),
            t => t.clone(),
        };
        let Some((family, args)) = head_and_args(&t) else {
            return Ok(t);
        };
        let args: Vec<Ty> = args.into_iter().cloned().collect();
        let instances = &self.iface.family_instances;
        match family_result(instances.iter().filter(|i| i.family == family), &args) {
            Some(t) => self.reduce_families(&t),
            None => Ok(t),
        }
    }

    /// Whether `t` is a type family with all its arguments.
    fn is_family(&self, t: &Ty) -> bool {
        head_and_args(t).is_some_and(|(family, args)| {
            let instances = &self.iface.family_instances;
            instances
                .iter()
                .any(|i| i.family == family && i.args.len() == args.len())
        })
    }

    fn has_family(&self, t: &Ty) -> bool {
        self.is_family(t) || matches!(t, Ty::App(f, a) if self.has_family(f) || self.has_family(a))
    }

    /// Solves the equalities as far as possible. Whether that decided a type variable.
    fn solve_equalities(&mut self) -> Result<bool, Unresolved> {
        let mut decided = false;
        loop {
            let mut changed = false;
            for (goal, a, b) in std::mem::take(&mut self.equalities) {
                let (a, b) = (self.reduce(&a)?, self.reduce(&b)?);
                if !self.unify(goal, &a, &b) {
                    return Err(Unresolved::NoInstance(self.shown(goal)));
                }
                changed |= self.zonk(&a) != a || self.zonk(&b) != b;
            }
            decided |= changed;
            if !changed {
                return Ok(decided);
            }
        }
    }

    fn spend(&mut self, p: &Pred) -> Result<(), Unresolved> {
        let size = p.args.iter().map(type_size).sum();
        self.work = self.work.checked_sub(size).ok_or(Unresolved::Limit)?;
        Ok(())
    }

    /// Decides type variables of the goals `waiting` by dependencies, as type inference does.
    fn improve(&mut self, waiting: &[usize]) -> Result<bool, Unresolved> {
        let mut preds: Vec<(usize, Pred)> = Vec::new();
        for goal in waiting {
            let first = preds.len();
            let p = self.reduced(&self.goals[*goal].pred.clone())?;
            preds.push((*goal, p));
            let mut i = first;
            while i < preds.len() {
                let p = preds[i].1.clone();
                self.spend(&p)?;
                for s in self.iface.class_supers.get(&p.class).into_iter().flatten() {
                    let s = s.map(|t| t.map_gen(&|g| p.args[g as usize].clone()));
                    if !preds[first..].iter().any(|(_, q)| *q == s) {
                        preds.push((*goal, s));
                    }
                }
                i += 1;
            }
        }
        let equations = self.equations_of_goals(&preds);
        if self.unify_all(equations)? {
            return Ok(true);
        }
        let equations = self.equations_of_instances(&preds);
        self.unify_all(equations)
    }

    fn equations_of_goals(&self, preds: &[(usize, Pred)]) -> Vec<(usize, Ty, Ty)> {
        let mut out = Vec::new();
        for (i, (goal, p)) in preds.iter().enumerate() {
            for dep in self.iface.class_fundeps.get(&p.class).into_iter().flatten() {
                let same = |q: &Pred| {
                    let equal = |i: &u32| q.args[*i as usize] == p.args[*i as usize];
                    q.class == p.class && dep.lhs.iter().all(equal)
                };
                if let Some((_, q)) = preds[..i].iter().find(|(_, q)| same(q)) {
                    let pair = |r: &u32| {
                        let r = *r as usize;
                        (*goal, q.args[r].clone(), p.args[r].clone())
                    };
                    out.extend(dep.rhs.iter().map(pair));
                }
            }
        }
        out
    }

    fn equations_of_instances(&mut self, preds: &[(usize, Pred)]) -> Vec<(usize, Ty, Ty)> {
        let mut out = Vec::new();
        for (goal, p) in preds {
            for dep in self.iface.class_fundeps.get(&p.class).into_iter().flatten() {
                for inst in &self.iface.instance_table {
                    if inst.class != p.class {
                        continue;
                    }
                    let Some(mut sub) = improvement(dep, &inst.heads, &p.args) else {
                        continue;
                    };
                    for g in 0..inst.ngen {
                        sub.entry(g).or_insert_with(|| fresh(&mut self.subst));
                    }
                    for r in &dep.rhs {
                        let r = *r as usize;
                        let known = inst.heads[r].map_gen(&|g| sub[&g].clone());
                        out.push((*goal, known, p.args[r].clone()));
                    }
                }
            }
        }
        out
    }

    /// Makes the types of the equations equal. `false` if that decided nothing: they already
    /// were, or what is left waits for a type family.
    fn unify_all(&mut self, equations: Vec<(usize, Ty, Ty)>) -> Result<bool, Unresolved> {
        let mut changed = false;
        for (goal, a, b) in equations {
            let (a, b) = (self.reduce(&a)?, self.reduce(&b)?);
            // The goal stays, so the equation comes again when a family has its type.
            let kept = self.equalities.len();
            if !self.unify(goal, &a, &b) {
                return Err(Unresolved::NoInstance(self.shown(goal)));
            }
            self.equalities.truncate(kept);
            changed |= self.zonk(&a) != a || self.zonk(&b) != b;
        }
        Ok(changed)
    }

    /// Makes `a` and `b` equal for `goal`. What waits for a type family becomes an equality.
    fn unify(&mut self, goal: usize, a: &Ty, b: &Ty) -> bool {
        let (a, b) = (self.zonk(a), self.zonk(b));
        match (&a, &b) {
            _ if a == b => true,
            (Ty::Var(v), t) | (t, Ty::Var(v)) if !has_var(t, *v) => {
                self.subst[*v as usize] = Some(t.clone());
                true
            }
            (Ty::Var(_), t) | (t, Ty::Var(_)) if !self.has_family(t) => false,
            (Ty::Var(_), _) | (_, Ty::Var(_)) => {
                self.equalities.push((goal, a, b));
                true
            }
            _ if self.is_family(&a) || self.is_family(&b) => {
                let waits = !is_closed(&a) || !is_closed(&b);
                if waits {
                    self.equalities.push((goal, a, b));
                }
                waits
            }
            (Ty::App(f, x), Ty::App(g, y)) => self.unify(goal, f, g) && self.unify(goal, x, y),
            _ => false,
        }
    }

    fn zonk(&self, t: &Ty) -> Ty {
        match t {
            Ty::Var(v) => match &self.subst[*v as usize] {
                Some(t) => self.zonk(t),
                None => t.clone(),
            },
            Ty::App(f, a) => Ty::App(Box::new(self.zonk(f)), Box::new(self.zonk(a))),
            t => t.clone(),
        }
    }

    fn dict(&self, goal: usize, chosen: &mut Vec<(Pred, &'a HaskellInstanceSig)>) -> HaskellDict {
        let Some((inst, context)) = &self.goals[goal].chosen else {
            unreachable!("every goal has an instance");
        };
        chosen.push((self.shown(goal), inst));
        HaskellDict {
            core_symbol: inst.core_symbol.clone(),
            args: context.iter().map(|g| self.dict(*g, chosen)).collect(),
        }
    }
}

fn fresh(subst: &mut Vec<Option<Ty>>) -> Ty {
    subst.push(None);
    Ty::Var(subst.len() as u32 - 1)
}

pub(crate) fn has_var(t: &Ty, v: u32) -> bool {
    match t {
        Ty::Var(w) => *w == v,
        Ty::App(f, a) => has_var(f, v) || has_var(a, v),
        _ => false,
    }
}

pub(crate) fn is_closed(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) | Ty::Gen(_) => false,
        Ty::Con(_) | Ty::Bound(..) => true,
        Ty::Forall(q) => q.types().all(is_closed),
        Ty::App(f, a) => is_closed(f) && is_closed(a),
    }
}

fn type_size(ty: &Ty) -> usize {
    match ty {
        Ty::App(f, a) => 1 + type_size(f) + type_size(a),
        Ty::Forall(q) => 1 + q.types().map(type_size).sum::<usize>(),
        _ => 1,
    }
}
