//! The search of `HaskellInterface::resolve_instance` (ADR 0166, ADR 0210).

use crate::infer::fundeps::improvement;
use crate::infer::{Candidate, Choice, choose_instance, instance_context};
use crate::program::{HaskellDict, HaskellInstanceSig, HaskellInterface};
use crate::types::{Pred, Ty};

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
    subst: Vec<Option<Ty>>,
    work: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(iface: &'a HaskellInterface) -> Self {
        Resolver {
            iface,
            goals: Vec::new(),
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
            let Some(first) = waiting.first() else {
                return Ok(self.dict(0, chosen));
            };
            if !self.improve(&waiting)? {
                return Err(Unresolved::NoInstance(self.shown(*first)));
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
        let p = self.goals[goal].pred.map(|t| self.zonk(t));
        self.spend(&p)?;
        let open = !p.args.iter().all(is_closed);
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
                self.goals[goal].chosen = Some((inst, context.clone()));
                Ok(Some(context))
            }
            Choice::Overlapping(_) => Err(Unresolved::Overlapping(self.shown(goal))),
            Choice::None | Choice::Later if open => Ok(None),
            Choice::None | Choice::Later => Err(Unresolved::NoInstance(p)),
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
            let p = self.goals[*goal].pred.map(|t| self.zonk(t));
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

    /// Makes the types of the equations equal. `false` if they already were.
    fn unify_all(&mut self, equations: Vec<(usize, Ty, Ty)>) -> Result<bool, Unresolved> {
        let mut changed = false;
        for (goal, a, b) in equations {
            let (a, b) = (self.zonk(&a), self.zonk(&b));
            if a != b {
                changed = true;
                if !self.unify(&a, &b) {
                    return Err(Unresolved::NoInstance(self.shown(goal)));
                }
            }
        }
        Ok(changed)
    }

    fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let (a, b) = (self.zonk(a), self.zonk(b));
        match (&a, &b) {
            _ if a == b => true,
            (Ty::Var(v), t) | (t, Ty::Var(v)) => {
                let free = !has_var(t, *v);
                if free {
                    self.subst[*v as usize] = Some(t.clone());
                }
                free
            }
            (Ty::App(f, x), Ty::App(g, y)) => self.unify(f, g) && self.unify(x, y),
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

fn has_var(t: &Ty, v: u32) -> bool {
    match t {
        Ty::Var(w) => *w == v,
        Ty::App(f, a) => has_var(f, v) || has_var(a, v),
        _ => false,
    }
}

pub(crate) fn is_closed(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) | Ty::Gen(_) => false,
        Ty::Con(_) => true,
        Ty::App(f, a) => is_closed(f) && is_closed(a),
    }
}

fn type_size(ty: &Ty) -> usize {
    match ty {
        Ty::App(f, a) => 1 + type_size(f) + type_size(a),
        _ => 1,
    }
}
