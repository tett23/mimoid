//! The roles of type parameters, and the instances that take the methods of the type inside a
//! newtype (ADR 0221).

use super::*;

/// What a type may do with a parameter, as in GHC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// No value has it.
    Phantom,
    /// The parameter can be another type with the same representation.
    Representational,
    /// Only the type itself will do.
    Nominal,
}

/// The first of the numbers for the parameters that an instance head leaves out.
const LEFT_OUT: u32 = 1 << 30;

fn uses_gen(t: &Ty, g: u32) -> bool {
    match t {
        Ty::Gen(i) => *i == g,
        Ty::App(f, a) => uses_gen(f, g) || uses_gen(a, g),
        Ty::Forall(q) => q.types().any(|t| uses_gen(t, g)),
        Ty::Con(_) | Ty::Var(_) | Ty::Bound(..) => false,
    }
}

/// The type constructors in `t`.
fn type_names(t: &Ty, out: &mut Vec<String>) {
    match t {
        Ty::Con(c) => out.push(c.clone()),
        Ty::App(f, a) => {
            type_names(f, out);
            type_names(a, out);
        }
        Ty::Forall(q) => q.types().for_each(|t| type_names(t, out)),
        Ty::Gen(_) | Ty::Var(_) | Ty::Bound(..) => {}
    }
}

/// The role of argument `i` of a type with the roles `roles`.
fn role_at(roles: &[Role], i: usize) -> Role {
    roles.get(i).copied().unwrap_or(Role::Nominal)
}

impl Infer<'_> {
    pub(super) fn declare_roles(&mut self, ra: &CstNode) -> R<()> {
        let name = ra.child_rule("ConId").map(text).ok_or("bad role")?;
        let TypeEntity::Data { qual, arity, .. } = self
            .lookup_type(&name)
            .map_err(|_| format!("role annotation for unknown type '{name}'"))?
        else {
            return Ok(());
        };
        let mut roles = Vec::new();
        for r in ra.child_rules("Role") {
            roles.push(match text(r).as_str() {
                "nominal" => Role::Nominal,
                "representational" => Role::Representational,
                // The fields decide `_`.
                _ => Role::Phantom,
            });
        }
        if roles.len() != arity {
            return Err(at_place(
                place(ra),
                &format!(
                    "the role annotation for '{name}' has {} roles, but the type has {arity} parameters",
                    roles.len()
                ),
            ));
        }
        self.own_roles.insert(qual, roles);
        Ok(())
    }

    /// The constructors of the type `name`, exported or not.
    fn ctors_of_type(&self, name: &str) -> Vec<Arc<CtorInfo>> {
        let own = self.scope.ctors.values().flatten();
        let mut out: Vec<Arc<CtorInfo>> = Vec::new();
        for c in own.chain(self.prog.ctors.values()) {
            if c.type_name == name && !out.iter().any(|o| o.name == c.name) {
                out.push(c.clone());
            }
        }
        out
    }

    /// The roles of the parameters of the type `name`.
    fn roles(&self, name: &str) -> Vec<Role> {
        // The roles of recursive types grow until nothing changes.
        let mut known: BTreeMap<String, Vec<Role>> = BTreeMap::new();
        let mut open: Vec<(String, Vec<Arc<CtorInfo>>)> = Vec::new();
        let mut todo = vec![name.to_owned()];
        while let Some(n) = todo.pop() {
            if known.contains_key(&n) {
                continue;
            }
            let written = self.own_roles.get(&n).or_else(|| self.prog.roles.get(&n));
            let ctors = self.ctors_of_type(&n);
            let Some(first) = ctors.first() else {
                // The compiler knows what is in the types without constructors.
                let roles = written.cloned();
                known.insert(n, roles.unwrap_or_else(|| vec![Role::Representational; 64]));
                continue;
            };
            let params = split_fun(&first.scheme.ty, first.arity).1.spine().1.len();
            ctors
                .iter()
                .for_each(|c| type_names(&c.scheme.ty, &mut todo));
            let roles = written.cloned();
            known.insert(
                n.clone(),
                roles.unwrap_or_else(|| vec![Role::Phantom; params]),
            );
            open.push((n, ctors));
        }
        loop {
            let mut changed = false;
            for (n, ctors) in &open {
                let mut roles = known[n].clone();
                for c in ctors {
                    let fields = split_fun(&c.scheme.ty, c.arity).0;
                    for t in &fields {
                        self.add_roles(t, Role::Representational, &known, &mut roles);
                    }
                    for t in c.scheme.preds.iter().flat_map(|p| &p.args) {
                        self.add_roles(t, Role::Nominal, &known, &mut roles);
                    }
                }
                if roles != known[n] {
                    known.insert(n.clone(), roles);
                    changed = true;
                }
            }
            if !changed {
                return known.remove(name).unwrap_or_default();
            }
        }
    }

    fn add_roles(&self, t: &Ty, role: Role, known: &BTreeMap<String, Vec<Role>>, out: &mut [Role]) {
        if let Ty::Forall(q) = t {
            self.add_roles(&q.ty, role, known, out);
            for t in q.preds.iter().flat_map(|p| &p.args) {
                self.add_roles(t, Role::Nominal, known, out);
            }
            return;
        }
        let (head, args) = t.spine();
        let roles = match head {
            Ty::Con(c) if !self.families.contains_key(c) => known.get(c).map(Vec::as_slice),
            _ => None,
        };
        if let Ty::Gen(i) = head
            && let Some(r) = out.get_mut(*i as usize)
        {
            *r = role.max(*r);
        }
        for (i, a) in args.into_iter().enumerate() {
            match role_at(roles.unwrap_or_default(), i) {
                Role::Phantom => {}
                r => self.add_roles(a, role.max(r), known, out),
            }
        }
    }

    /// Whether `t` has the parameter `g` where the type inside the newtype cannot stand for the
    /// newtype. `inside` is the head of the former and the number of its arguments.
    fn is_nominal_in(&self, t: &Ty, g: u32, inside: (&Ty, usize)) -> bool {
        if !uses_gen(t, g) {
            return false;
        }
        if let Ty::Forall(q) = t {
            let mut preds = q.preds.iter().flat_map(|p| &p.args);
            return preds.any(|a| uses_gen(a, g)) || self.is_nominal_in(&q.ty, g, inside);
        }
        let (mut head, args) = t.spine();
        let mut skip = 0;
        if *head == Ty::Gen(g) {
            (head, skip) = inside;
        }
        let roles = match head {
            Ty::Con(c) if !self.families.contains_key(c) => self.roles(c),
            _ => Vec::new(),
        };
        args.into_iter()
            .enumerate()
            .any(|(i, a)| match role_at(&roles, skip + i) {
                Role::Phantom => false,
                Role::Representational => self.is_nominal_in(a, g, inside),
                Role::Nominal => uses_gen(a, g),
            })
    }

    /// The number of arguments that the parameter `g` of `class` takes.
    fn arity_of_param(&self, class: &str, g: u32, seen: &mut Vec<(String, u32)>) -> R<usize> {
        fn arity(t: &Ty, g: u32) -> usize {
            if let Ty::Forall(q) = t {
                return q.types().map(|t| arity(t, g)).max().unwrap_or(0);
            }
            let (head, args) = t.spine();
            let own = if *head == Ty::Gen(g) { args.len() } else { 0 };
            args.into_iter().map(|a| arity(a, g)).fold(own, usize::max)
        }
        if seen.iter().any(|(c, i)| c == class && *i == g) {
            return Ok(0);
        }
        seen.push((class.to_owned(), g));
        let ci = self.class_info(class)?;
        let mut most = ci
            .methods
            .iter()
            .map(|(_, s)| arity(&s.ty, g))
            .max()
            .unwrap_or(0);
        let method_preds = ci.methods.iter().flat_map(|(_, s)| &s.preds);
        for p in ci.supers.iter().chain(method_preds) {
            for (i, a) in p.args.iter().enumerate() {
                if *a == Ty::Gen(g) {
                    most = most.max(self.arity_of_param(&p.class, i as u32, seen)?);
                }
            }
        }
        Ok(most)
    }

    /// The head of an instance through a newtype, and the same with the type inside for the
    /// newtype. A `deriving` clause names the newtype with `all` its parameters, of which the
    /// class may want fewer.
    pub(super) fn newtype_heads(
        &self,
        class: &str,
        mut heads: Vec<Ty>,
        all: bool,
    ) -> R<(Vec<Ty>, Vec<Ty>)> {
        let last = heads.pop().ok_or("bad instance")?;
        let shown = class_display(class).to_owned();
        let (Ty::Con(name), args) = last.spine() else {
            return Err(format!("deriving newtype {shown} needs a newtype"));
        };
        let ctors = self.ctors_of_type(name);
        let [ctor] = &ctors[..] else {
            return Err(format!(
                "deriving newtype is only valid on newtype ('{name}')"
            ));
        };
        if !ctor.is_newtype {
            return Err(format!(
                "deriving newtype is only valid on newtype ('{name}')"
            ));
        }
        let (fields, result) = split_fun(&ctor.scheme.ty, 1);
        let params = result.spine().1.len();
        let mut args: Vec<Ty> = args.into_iter().cloned().collect();
        if all {
            let g = self.class_info(class)?.params - 1;
            let wanted = self.arity_of_param(class, g, &mut Vec::new())?;
            let left = args.len().checked_sub(wanted).ok_or_else(|| {
                format!(
                    "cannot derive '{shown}' for '{}': it has too few type parameters",
                    base_of(name)
                )
            })?;
            args.truncate(left);
        }
        let mut inside = fields[0].map_gen(&|i| match args.get(i as usize) {
            Some(t) => t.clone(),
            None => Ty::Gen(LEFT_OUT + i),
        });
        for i in (args.len()..params).rev() {
            let g = LEFT_OUT + i as u32;
            inside = match inside {
                Ty::App(f, a) if *a == Ty::Gen(g) && !uses_gen(&f, g) => *f,
                _ => {
                    return Err(format!(
                        "cannot derive '{shown}' for '{}' through its newtype: the type of its field does not end with the last type parameter",
                        base_of(name)
                    ));
                }
            };
        }
        let mut own = heads.clone();
        own.push(tapps(Ty::Con(name.clone()), args));
        heads.push(inside);
        Ok((own, heads))
    }

    /// Fails if a method of `class` has the newtype `own` where `inside` cannot stand for it.
    pub(super) fn check_newtype_methods(&self, class: &ClassInfo, own: &Ty, inside: &Ty) -> R<()> {
        let g = class.params - 1;
        let (head, args) = inside.spine();
        let fail = |why: String| {
            let name = own.head_con().map(base_of).unwrap_or_default();
            Err(format!(
                "cannot derive '{}' for '{name}' through its newtype: {why}",
                class_display(&class.name)
            ))
        };
        if let Some(f) = self
            .families
            .iter()
            .find(|(_, f)| f.class.as_ref().is_some_and(|(c, _)| *c == class.name))
        {
            return fail(format!(
                "the class has the associated type '{}'",
                base_of(f.0)
            ));
        }
        for (m, s) in &class.methods {
            let mut preds = s.preds.iter().flat_map(|p| &p.args);
            if preds.any(|t| uses_gen(t, g)) || self.is_nominal_in(&s.ty, g, (head, args.len())) {
                return fail(format!(
                    "the type of '{m}' uses '{}' in a nominal role",
                    class.param_names.last().map_or("", String::as_str)
                ));
            }
        }
        Ok(())
    }
}
