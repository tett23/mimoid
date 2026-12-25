//! Type synonyms that stand for constraints, of `ConstraintKinds` (ADR 0221).

use super::*;

/// The head of the right-hand side of a synonym for constraints. Its arguments are the
/// constraints, each a class at its arguments. No type of the source has the name.
const CONSTRAINTS: &str = "constraints";

/// The constraints that the right-hand side of a synonym stands for, if it is not a type.
fn constraints_of(rhs: &Ty) -> Option<Vec<Pred>> {
    let (head, constraints) = rhs.spine();
    if *head != tcon(CONSTRAINTS) {
        return None;
    }
    Some(
        constraints
            .into_iter()
            .map(|c| {
                let (class, args) = c.spine();
                Pred {
                    class: match class {
                        Ty::Con(name) => name.clone(),
                        _ => String::new(),
                    },
                    args: args.into_iter().cloned().collect(),
                }
            })
            .collect(),
    )
}

/// The only type application in `te`, if it is nothing else.
fn only_app(te: &CstNode) -> Option<&CstNode> {
    if te.child_rule("Forall").is_some() || te.has_token("->") || te.has_token("=>") {
        return None;
    }
    match te.child_rules("TypeApp")[..] {
        [app] => Some(app),
        _ => None,
    }
}

impl TyConv<'_, '_> {
    fn is_constraint(&self, ta: &CstNode) -> bool {
        let atoms = ta.child_rules("TypeAtom");
        let is_class = |name: &str| match self.inf.scope.types.get(name).map(Vec::as_slice) {
            Some([TypeEntity::Class { .. }]) => true,
            Some([TypeEntity::Synonym { rhs, .. }]) => constraints_of(rhs).is_some(),
            _ => false,
        };
        if let Ok(Some(op)) = self.last_operator(ta) {
            return op == families::EQUAL || is_class(&op);
        }
        let Some(first) = atoms.first() else {
            return false;
        };
        if text(first) == families::EQUAL {
            return true;
        }
        if let Some(q) = first.child_rule("QConId") {
            return is_class(&text(q));
        }
        if atoms.len() > 1 || first.child_rule("LParen").is_none() {
            return false;
        }
        if let Some(kind) = first.child_rule("KindSig") {
            let kind = kind.child_rule("TypeExpr").and_then(only_app).map(text);
            return kind.is_some_and(|k| base_of(&k) == "Constraint");
        }
        let parts = first.child_rules("TypeExpr");
        !parts.is_empty()
            && parts
                .iter()
                .all(|te| only_app(te).is_some_and(|a| self.is_constraint(a)))
    }

    /// The right-hand side `te` of a synonym with `params` parameters and the number of its
    /// parameters, if it stands for constraints. `type S = Show` has the parameter that it
    /// leaves out.
    pub(super) fn constraint_synonym(
        &mut self,
        te: &CstNode,
        params: usize,
    ) -> R<Option<(usize, Ty)>> {
        let Some(app) = only_app(te).filter(|a| self.is_constraint(a)) else {
            return Ok(None);
        };
        let mut total = params;
        let atoms = app.child_rules("TypeAtom");
        let name = atoms.first().and_then(|a| a.child_rule("QConId")).map(text);
        let preds = match name {
            Some(name) if name != families::EQUAL => {
                let wanted = match self.inf.lookup_type(&name) {
                    Ok(TypeEntity::Synonym { params, .. }) => params,
                    _ => {
                        let class = self.inf.lookup_class(&name)?;
                        match self.inf.own_class_params.get(&class) {
                            Some(n) => *n,
                            None => self.inf.class_info(&class)?.params as usize,
                        }
                    }
                };
                let mut args = atoms[1..]
                    .iter()
                    .map(|a| self.type_atom(a))
                    .collect::<R<Vec<_>>>()?;
                while args.len() < wanted {
                    args.push(Ty::Gen(total as u32));
                    total += 1;
                }
                self.named_constraints(atoms[0], &name, args, &text(app))?
            }
            _ => self.context_app(app)?,
        };
        let constraints = preds
            .into_iter()
            .map(|p| tapps(Ty::Con(p.class), p.args))
            .collect();
        Ok(Some((total, tapps(tcon(CONSTRAINTS), constraints))))
    }

    /// The constraints of the class or the synonym `name` at `args`, written as `what`.
    pub(super) fn named_constraints(
        &self,
        node: &CstNode,
        name: &str,
        args: Vec<Ty>,
        what: &str,
    ) -> R<Vec<Pred>> {
        if node.child_rule("VarId").is_some() {
            return Err(at_place(
                place(node),
                &format!("the constraint '{what}' has the type variable '{name}' as its class"),
            ));
        }
        if let Ok(TypeEntity::Synonym { params, rhs, .. }) = self.inf.lookup_type(name) {
            let Some(preds) = constraints_of(&rhs) else {
                return Err(at_place(
                    place(node),
                    &format!("the type synonym '{name}' is not a constraint"),
                ));
            };
            if params != args.len() {
                return Err(at_place(
                    place(node),
                    &format!(
                        "the constraint synonym '{name}' takes {params} arguments, but '{what}' gives {}",
                        args.len()
                    ),
                ));
            }
            return Ok(preds
                .iter()
                .map(|p| p.map(|t| t.map_gen(&|i| args[i as usize].clone())))
                .collect());
        }
        let class = self.inf.lookup_class(name)?;
        self.inf.check_class_args(node, &class, args.len(), what)?;
        Ok(vec![Pred { class, args }])
    }

    /// A class as the argument of a type, which has a parameter of a kind such as
    /// `Type -> Constraint`.
    pub(super) fn class_argument(&mut self, at: &CstNode) -> R<Option<Ty>> {
        let class = |s: &Self, q: &CstNode| match s.inf.scope.types.get(&text(q)).map(Vec::as_slice)
        {
            Some([TypeEntity::Class { qual }]) => Some(tcon(qual)),
            _ => None,
        };
        if let Some(q) = at.child_rule("QConId") {
            return Ok(class(self, q));
        }
        let [te] = at.child_rules("TypeExpr")[..] else {
            return Ok(None);
        };
        if at.child_rule("LParen").is_none() || at.child_rule("KindSig").is_some() {
            return Ok(None);
        }
        let Some(app) = only_app(te) else {
            return Ok(None);
        };
        let atoms = app.child_rules("TypeAtom");
        let head = atoms.first().and_then(|a| a.child_rule("QConId"));
        let Some(head) = head.and_then(|q| class(self, q)) else {
            return Ok(None);
        };
        let args = atoms[1..]
            .iter()
            .map(|a| self.type_atom(a))
            .collect::<R<Vec<_>>>()?;
        Ok(Some(tapps(head, args)))
    }
}

/// Fails if the right-hand side `rhs` of the synonym `name` stands for constraints.
pub(super) fn check_type_synonym(name: &str, rhs: &Ty) -> R<()> {
    match constraints_of(rhs) {
        Some(_) => Err(format!("the constraint synonym '{name}' is not a type")),
        None => Ok(()),
    }
}
