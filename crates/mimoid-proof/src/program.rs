//! The mCore functions of a list of proofs: as a Lean term, and as bytes for the cache key.
//!
//! One walk gives both, so that they number the variables in the same way.

use crate::lean_name;
use crate::sha256::Fields;
use mimoid_ir::frontend_ir::{
    ConstraintPred, CycleMode, EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr,
    FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::{Debug, Write};

/// Whether an integer operation wraps at 64 bits or is exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum IntKind {
    Wrap64,
    Exact,
    Unresolved,
}

/// The kind that the frontend gave to the operation `e`. mCore has no place for it yet, so no
/// operation on integers has a meaning.
fn int_kind(_e: &FrontendExpr) -> IntKind {
    IntKind::Unresolved
}

/// Whether the meaning of `op` depends on its kind. All other operations are `unresolved` in Lean.
fn has_int_kind(op: PrimOp) -> bool {
    use PrimOp as P;
    matches!(
        op,
        P::Add | P::Sub | P::Mul | P::Neg | P::Eq | P::Ne | P::Lt | P::Le | P::Gt | P::Ge
    )
}

/// The functions that a walk of a module reached, numbered in the order of the walk.
pub(crate) struct Program<'a> {
    module: &'a FrontendCoreModule,
    funcs: HashMap<&'a str, usize>,
    ctors: HashMap<&'a str, usize>,
    cafs: HashSet<&'a str>,
    /// The places in `module.funcs` of the functions reached so far, by number.
    order: Vec<usize>,
    numbers: HashMap<usize, usize>,
    pub(crate) written: Vec<Written<'a>>,
}

/// A function that a proof reaches.
pub(crate) struct Written<'a> {
    pub(crate) name: &'a str,
    /// The Lean term of the function.
    lean: String,
    /// The hash of everything about the function except its name.
    pub(crate) key: [u8; 32],
    /// The numbers of the functions it uses, in the order of their first use.
    pub(crate) uses: Vec<usize>,
}

impl<'a> Program<'a> {
    pub(crate) fn new(module: &'a FrontendCoreModule) -> Self {
        let names =
            |i: &mut dyn Iterator<Item = &'a str>| i.enumerate().map(|(i, n)| (n, i)).collect();
        Self {
            module,
            funcs: names(&mut module.funcs.iter().map(|f| f.name.as_str())),
            ctors: names(&mut module.ctors.iter().map(|c| c.name.as_str())),
            cafs: module.cafs.iter().map(|c| c.func.as_str()).collect(),
            order: Vec::new(),
            numbers: HashMap::new(),
            written: Vec::new(),
        }
    }

    /// The number of `func`, which is a new one at its first use. `None` for a function that the
    /// module does not have.
    pub(crate) fn number(&mut self, func: &str) -> Option<usize> {
        let place = *self.funcs.get(func)?;
        let next = self.order.len();
        let number = *self.numbers.entry(place).or_insert(next);
        if number == next {
            self.order.push(place);
        }
        Some(number)
    }

    /// Writes the functions that have a number, and the ones they use. Call this on a thread with
    /// a large stack: an expression can be deep.
    pub(crate) fn write(&mut self) {
        while let Some(&place) = self.order.get(self.written.len()) {
            let func = &self.module.funcs[place];
            let written = Body::new(self).func(func);
            self.written.push(written);
        }
    }

    /// The functions that the ones in `roots` reach, which are numbers.
    pub(crate) fn reached(&self, roots: &[usize]) -> Vec<&Written<'a>> {
        let mut seen = vec![false; self.written.len()];
        let mut order = Vec::new();
        let add = |order: &mut Vec<usize>, seen: &mut [bool], fs: &[usize]| {
            for &f in fs {
                if !std::mem::replace(&mut seen[f], true) {
                    order.push(f);
                }
            }
        };
        add(&mut order, &mut seen, roots);
        let mut next = 0;
        while let Some(&f) = order.get(next) {
            add(&mut order, &mut seen, &self.written[f].uses);
            next += 1;
        }
        order.into_iter().map(|f| &self.written[f]).collect()
    }

    /// The Lean module `Prog`.
    pub(crate) fn lean(&self) -> String {
        let mut out = String::from(
            "import Mimoid.Syntax\n\
             set_option maxRecDepth 1000000\n\
             namespace Prog\n",
        );
        for (i, f) in self.written.iter().enumerate() {
            if let Some(name) = lean_name::of_func(f.name) {
                let _ = writeln!(out, "def {name} : Mimoid.FnName := {i}");
            }
        }
        for (i, f) in self.written.iter().enumerate() {
            let _ = writeln!(out, "def f{i} : Mimoid.Fn := {}", f.lean);
        }
        let all: Vec<String> = (0..self.written.len()).map(|i| format!("f{i}")).collect();
        let _ = writeln!(
            out,
            "def program : Mimoid.Program := Mimoid.Program.ofList [{}]\nend Prog",
            all.join(", ")
        );
        out
    }
}

/// The names in scope. Each binding has its own number, so the names do not matter.
#[derive(Default)]
struct Scope<'a> {
    next: usize,
    names: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Scope<'a> {
    fn bind(&mut self, name: &'a str) -> usize {
        let n = self.next;
        self.next += 1;
        self.names.entry(name).or_default().push(n);
        n
    }

    fn unbind(&mut self, name: &str) {
        self.names.get_mut(name).and_then(Vec::pop);
    }

    fn get(&self, name: &str) -> Option<usize> {
        self.names.get(name)?.last().copied()
    }
}

/// The writer of one function.
struct Body<'p, 'a> {
    program: &'p mut Program<'a>,
    key: Fields,
    lean: String,
    /// More than zero inside an expression without a meaning, which only the key contains.
    muted: usize,
    vars: Scope<'a>,
    joins: Scope<'a>,
    uses: Vec<usize>,
    ctors: BTreeSet<usize>,
    builtins: BTreeSet<&'a str>,
    effects: BTreeSet<&'a str>,
}

impl<'p, 'a> Body<'p, 'a> {
    fn new(program: &'p mut Program<'a>) -> Self {
        Self {
            program,
            key: Fields::default(),
            lean: String::new(),
            muted: 0,
            vars: Scope::default(),
            joins: Scope::default(),
            uses: Vec::new(),
            ctors: BTreeSet::new(),
            builtins: BTreeSet::new(),
            effects: BTreeSet::new(),
        }
    }

    fn func(mut self, f: &'a FrontendFunc) -> Written<'a> {
        let FrontendFunc {
            name,
            is_pub,
            params,
            param_types,
            ret_type,
            constraints,
            erased_params,
            unique_params,
            assumes,
            inline_hint,
            body,
        } = f;
        let numbers = self.bind(params);
        self.debug(&(is_pub, param_types, ret_type, constraints));
        self.debug(&(erased_params, unique_params, inline_hint));
        let caf = self.program.cafs.contains(name.as_str());
        self.debug(&caf);
        self.out(&format!("⟨{numbers:?}, "));
        self.key.count(assumes.len());
        self.assumes(assumes, body);
        self.out("⟩");
        self.declarations();
        Written {
            name,
            lean: self.lean,
            key: self.key.sha256(),
            uses: self.uses,
        }
    }

    /// Adds the declarations of the constructors, builtins, and host effects that the body uses.
    fn declarations(&mut self) {
        let module = self.program.module;
        for &c in &self.ctors {
            self.key.add(format!("{:?}", module.ctors[c]));
        }
        for b in module
            .builtins
            .iter()
            .filter(|b| self.builtins.contains(b.name.as_str()))
        {
            self.key.add(format!("{b:?}"));
        }
        for h in module
            .host_effects
            .iter()
            .filter(|h| self.effects.contains(h.op.as_str()))
        {
            self.key.add(format!("{h:?}"));
        }
    }

    fn out(&mut self, lean: &str) {
        if self.muted == 0 {
            self.lean.push_str(lean);
        }
    }

    fn debug(&mut self, value: &dyn Debug) {
        self.key.add(format!("{value:?}"));
    }

    fn bind(&mut self, names: &'a [String]) -> Vec<usize> {
        self.key.count(names.len());
        names.iter().map(|n| self.vars.bind(n)).collect()
    }

    fn unbind(&mut self, names: &[String]) {
        names.iter().rev().for_each(|n| self.vars.unbind(n));
    }

    /// The number of a variable, or its name when nothing binds it.
    fn var(&mut self, name: &'a str) -> Option<usize> {
        let n = self.vars.get(name);
        match n {
            Some(n) => self.key.add("v").count(n),
            None => self.key.add("free").add(name),
        };
        if n.is_none() {
            self.func_name(name);
        }
        n
    }

    /// The number of the function `name` in `Prog`.
    fn func_name(&mut self, name: &'a str) -> Option<usize> {
        self.key.add(name);
        let n = self.program.number(name)?;
        if !self.uses.contains(&n) {
            self.uses.push(n);
        }
        Some(n)
    }

    /// `body` where every one of `preds` holds.
    fn assumes(&mut self, preds: &'a [ConstraintPred], body: &'a FrontendExpr) {
        let Some((pred, rest)) = preds.split_first() else {
            return self.expr(body);
        };
        let (name, var) = match pred {
            ConstraintPred::GtZero(x) => ("gtZero", x),
            ConstraintPred::GeZero(x) => ("geZero", x),
            ConstraintPred::NeZero(x) => ("neZero", x),
        };
        self.key.add(name);
        match self.var(var) {
            Some(n) => {
                self.out(&format!("(.assume (.{name} {n}) "));
                self.assumes(rest, body);
                self.out(")");
            }
            None => self.unsupported("Assume", |s| s.assumes(rest, body)),
        }
    }

    /// An expression that has no meaning in Lean: `parts` only adds to the key.
    fn unsupported(&mut self, what: &str, parts: impl FnOnce(&mut Self)) {
        self.out(&format!("(.unsupported {})", lean_name::string(what)));
        self.key.add(what);
        self.muted += 1;
        parts(self);
        self.muted -= 1;
    }

    fn exprs(&mut self, es: &'a [FrontendExpr]) {
        self.key.count(es.len());
        self.out("[");
        for (i, e) in es.iter().enumerate() {
            if i > 0 {
                self.out(", ");
            }
            self.expr(e);
        }
        self.out("]");
    }

    /// `(.<name> <number> [..])` for a call of a function, or no meaning without that function.
    fn call(&mut self, name: &str, what: &str, func: &'a str, args: &'a [FrontendExpr]) {
        self.key.add(name);
        match self.func_name(func) {
            Some(n) => {
                self.out(&format!("(.{name} {n} "));
                self.exprs(args);
                self.out(")");
            }
            None => self.unsupported(what, |s| s.exprs(args)),
        }
    }

    fn expr(&mut self, e: &'a FrontendExpr) {
        use FrontendExpr as E;
        match e {
            E::Var(x) => match self.var(x) {
                Some(n) => self.out(&format!("(.var {n})")),
                None => self.unsupported("Var", |_| ()),
            },
            E::IntLit(n) => {
                self.key.add("int").add(n.to_le_bytes());
                self.out(&format!("(.int ({n}))"));
            }
            E::BoolLit(b) => {
                self.key.add("bool").add([u8::from(*b)]);
                self.out(&format!("(.bool {b})"));
            }
            E::StrLit(s) => {
                self.key.add("str").add(s);
                self.out(&format!("(.str {})", lean_name::string(s)));
            }
            E::BigIntLit { neg, words } => {
                self.key.add("big");
                self.debug(&(neg, words));
                let digits: String = words.iter().rev().map(|w| format!("{w:016x}")).collect();
                let sign = if *neg { "-" } else { "" };
                self.out(&format!("(.big ({sign}0x0{digits}))"));
            }
            E::UnitLit => {
                self.key.add("unit");
                self.out(".unit");
            }
            E::HostOpaqueLit { type_tag, handle } => self.unsupported("HostOpaqueLit", |s| {
                s.key.add(type_tag).add(handle.to_le_bytes());
            }),
            E::FloatLit(x) => self.unsupported("FloatLit", |s| {
                s.key.add(x.to_bits().to_le_bytes());
            }),
            E::Erased => self.unsupported("Erased", |_| ()),
            E::Let {
                name,
                value,
                body,
                purity,
            } => {
                self.key.add("let");
                self.debug(purity);
                self.binding("let_", name, value, body);
            }
            E::LetThunk {
                name,
                cycle_mode,
                value,
                body,
            } => {
                self.key.add("thunk").add(cycle(*cycle_mode));
                self.binding("thunk", name, value, body);
            }
            E::LetRec { bindings, body } => {
                self.key.add("letrec").count(bindings.len());
                let numbers: Vec<usize> =
                    bindings.iter().map(|b| self.vars.bind(&b.name)).collect();
                self.out("(.letrec [");
                for (i, (b, n)) in bindings.iter().zip(numbers).enumerate() {
                    self.key.add(cycle(b.cycle_mode));
                    self.out(&format!("{}({n}, ", if i > 0 { ", " } else { "" }));
                    self.expr(&b.value);
                    self.out(")");
                }
                self.out("] ");
                self.expr(body);
                self.out(")");
                bindings.iter().for_each(|b| self.vars.unbind(&b.name));
            }
            E::Force(x) => {
                self.key.add("force");
                self.out("(.force ");
                self.expr(x);
                self.out(")");
            }
            E::Join {
                name,
                params,
                body,
                cont,
            } => {
                self.key.add("join");
                // A jump from the body to the join itself has no meaning in Lean, so the body
                // must not find an outer join with the same name.
                let label = self.joins.bind(name);
                let numbers = self.bind(params);
                self.out(&format!("(.join {label} {numbers:?} "));
                self.expr(body);
                self.unbind(params);
                self.out(" ");
                self.expr(cont);
                self.out(")");
                self.joins.unbind(name);
            }
            E::Jump { name, args } => match self.joins.get(name) {
                Some(label) => {
                    self.key.add("jump").count(label);
                    self.out(&format!("(.jump {label} "));
                    self.exprs(args);
                    self.out(")");
                }
                None => self.unsupported("Jump", |s| {
                    s.key.add(name);
                    s.exprs(args);
                }),
            },
            E::Prim { op, args, .. } => {
                let kind = int_kind(e);
                self.key.add("prim");
                self.debug(op);
                self.debug(&kind);
                let kind = match kind {
                    IntKind::Wrap64 if has_int_kind(*op) => "wrap64",
                    IntKind::Exact if has_int_kind(*op) => "exact",
                    _ => "unresolved",
                };
                self.out(&format!("(.prim .{} .{kind} ", op_name(*op)));
                self.exprs(args);
                self.out(")");
            }
            E::MakeCon {
                tag,
                ctor_name,
                fields,
            } => {
                self.key.add("con");
                self.ctor(*tag, ctor_name);
                self.out(&format!("(.con {tag} "));
                self.exprs(fields);
                self.out(")");
            }
            E::Case {
                scrutinee,
                alts,
                default,
            } => {
                self.key.add("case");
                self.out("(.case ");
                self.expr(scrutinee);
                self.key.count(alts.len());
                self.out(" [");
                for (i, a) in alts.iter().enumerate() {
                    self.ctor(a.tag, &a.ctor_name);
                    let numbers = self.bind(&a.bindings);
                    let comma = if i > 0 { ", " } else { "" };
                    self.out(&format!("{comma}({}, {numbers:?}, ", a.tag));
                    self.expr(&a.body);
                    self.out(")");
                    self.unbind(&a.bindings);
                }
                self.out("] ");
                self.key.add([u8::from(default.is_some())]);
                match default {
                    Some(d) => {
                        self.out("(some ");
                        self.expr(d);
                        self.out(")");
                    }
                    None => self.out("none"),
                }
                self.out(")");
            }
            E::If {
                cond,
                then_br,
                else_br,
            } => {
                self.key.add("if");
                self.out("(.ite");
                for x in [cond, then_br, else_br] {
                    self.out(" ");
                    self.expr(x);
                }
                self.out(")");
            }
            E::App {
                func,
                args,
                is_tail,
            } => {
                self.debug(is_tail);
                self.call("app", "App", func, args);
            }
            E::Closure { func, captures } => self.call("clo", "Closure", func, captures),
            E::CallClosure {
                closure,
                args,
                is_tail,
            } => {
                self.key.add("call");
                self.debug(is_tail);
                self.out("(.call ");
                self.expr(closure);
                self.out(" ");
                self.exprs(args);
                self.out(")");
            }
            E::Assume { pred, body } => {
                self.key.add("assume");
                self.assumes(std::slice::from_ref(pred), body);
            }
            E::BuiltinCall { name, args } => self.unsupported("BuiltinCall", |s| {
                s.key.add(name);
                s.builtins.insert(name);
                s.exprs(args);
            }),
            E::HostCall { eff, op, args } => self.unsupported("HostCall", |s| {
                s.effect(eff.as_ref(), op);
                s.exprs(args);
            }),
            E::Perform {
                eff,
                op,
                effect_key,
                args,
            } => self.unsupported("Perform", |s| {
                s.effect(eff.as_ref(), op);
                s.key.count(usize::from(effect_key.is_some()));
                if let Some(k) = effect_key {
                    s.effect_key(k);
                }
                s.exprs(args);
            }),
            E::MakeEffectWitness { arg } => {
                self.unsupported("MakeEffectWitness", |s| s.effect_arg(arg));
            }
            E::Handle {
                body,
                handlers,
                ret,
            } => self.unsupported("Handle", |s| {
                s.expr(body);
                s.key.count(handlers.len());
                for h in handlers {
                    s.key.add(&h.op);
                    s.debug(&h.kind);
                    match &h.effect_match {
                        None => {
                            s.key.add("any");
                        }
                        Some(EffectKeyMatchExpr::Exact(k)) => {
                            s.key.add("exact");
                            s.effect_key(k);
                        }
                        Some(EffectKeyMatchExpr::EffectWide(eff)) => {
                            s.key.add("wide").add(eff);
                        }
                    }
                    s.bind(&h.params);
                    s.expr(&h.body);
                    s.unbind(&h.params);
                }
                s.key.count(usize::from(ret.is_some()));
                if let Some((x, r)) = ret {
                    s.scoped(x, r);
                }
            }),
            E::Resume(x) => self.unsupported("Resume", |s| s.expr(x)),
            E::While { cond, body } => self.unsupported("While", |s| {
                s.expr(cond);
                s.expr(body);
            }),
            E::Throw(x) => self.unsupported("Throw", |s| s.expr(x)),
            E::TryCatch {
                body,
                catch_var,
                handler,
            } => self.unsupported("TryCatch", |s| {
                s.expr(body);
                s.scoped(catch_var, handler);
            }),
            E::RecordMake { fields } => self.unsupported("RecordMake", |s| {
                s.key.count(fields.len());
                for (label, x) in fields {
                    s.key.add(label);
                    s.expr(x);
                }
            }),
            E::RecordGet { record, label } => self.unsupported("RecordGet", |s| {
                s.key.add(label);
                s.expr(record);
            }),
            E::RecordSet {
                record,
                label,
                value,
            } => self.unsupported("RecordSet", |s| {
                s.key.add(label);
                s.expr(record);
                s.expr(value);
            }),
        }
    }

    /// `(.<op> <name> <value> <body>)`, where only the body sees the name.
    fn binding(
        &mut self,
        op: &str,
        name: &'a str,
        value: &'a FrontendExpr,
        body: &'a FrontendExpr,
    ) {
        // The number comes before the numbers inside the value, as in the text.
        let n = self.vars.bind(name);
        self.vars.unbind(name);
        self.out(&format!("(.{op} {n} "));
        self.expr(value);
        self.out(" ");
        self.vars.names.entry(name).or_default().push(n);
        self.expr(body);
        self.vars.unbind(name);
        self.out(")");
    }

    fn scoped(&mut self, name: &'a str, body: &'a FrontendExpr) {
        self.vars.bind(name);
        self.expr(body);
        self.vars.unbind(name);
    }

    fn ctor(&mut self, tag: u32, name: &'a str) {
        self.key.count(tag as usize).add(name);
        self.ctors.extend(self.program.ctors.get(name));
    }

    fn effect(&mut self, eff: Option<&'a String>, op: &'a str) {
        self.debug(&eff);
        self.key.add(op);
        self.effects.insert(op);
    }

    fn effect_key(&mut self, k: &'a EffectKeyExpr<FrontendExpr>) {
        self.key.add(&k.effect).count(k.args.len());
        k.args.iter().for_each(|a| self.effect_arg(a));
    }

    fn effect_arg(&mut self, arg: &'a EffectKeyArgExpr<FrontendExpr>) {
        match arg {
            EffectKeyArgExpr::Type { origin, name, args } => {
                self.key.add("type").add(origin).add(name).count(args.len());
                args.iter().for_each(|a| self.effect_arg(a));
            }
            EffectKeyArgExpr::Literal(l) => {
                self.key.add("literal");
                self.debug(l);
            }
            EffectKeyArgExpr::Tuple(args) => {
                self.key.add("tuple").count(args.len());
                args.iter().for_each(|a| self.effect_arg(a));
            }
            EffectKeyArgExpr::EvidenceParam(n) => {
                self.key.add("param").count(*n as usize);
            }
            EffectKeyArgExpr::FromValue { value, kind } => {
                self.key.add("value");
                self.debug(kind);
                self.expr(value);
            }
            EffectKeyArgExpr::RuntimeWitness(value) => {
                self.key.add("witness");
                self.expr(value);
            }
        }
    }
}

/// How a thunk treats a cycle. The place that it reports comes from the lines of the source, so
/// it is not a part of the key: it only changes the text of an error.
const fn cycle(mode: CycleMode) -> &'static str {
    match mode {
        CycleMode::StrictCycleError => "strict",
        CycleMode::Blackhole => "blackhole",
        CycleMode::BlackholeAt(_) => "blackhole-at",
    }
}

/// The name of `op` in `Mimoid.Op`.
fn op_name(op: PrimOp) -> String {
    let name = format!("{op:?}");
    match op {
        PrimOp::AShr | PrimOp::LShr => name.to_lowercase(),
        _ => name[..1].to_lowercase() + &name[1..],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;
    use FrontendExpr as E;
    use mimoid_ir::builtins::ValType;
    use mimoid_ir::frontend_ir::{CafDecl, FrontendCtor, InlineHint, OriginId, Purity};

    fn var(x: &str) -> E {
        E::Var(x.to_owned())
    }

    fn let_(x: &str, value: E, body: E) -> E {
        E::Let {
            name: x.to_owned(),
            value: Box::new(value),
            body: Box::new(body),
            purity: None,
        }
    }

    fn app(f: &str, args: Vec<E>) -> E {
        E::App {
            func: f.to_owned(),
            args,
            is_tail: false,
        }
    }

    fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
        FrontendFunc {
            name: name.to_owned(),
            is_pub: false,
            params: params.iter().map(|p| (*p).to_owned()).collect(),
            param_types: vec![ValType::Unknown; params.len()],
            ret_type: ValType::Unknown,
            constraints: vec![],
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: vec![],
            inline_hint: InlineHint::None,
            body,
        }
    }

    fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
        FrontendCoreModule {
            schema_version: 2,
            source_lang: None,
            ctors: vec![],
            builtins: vec![],
            host_effects: vec![],
            funcs,
            origins: vec![],
            cafs: vec![],
        }
    }

    /// The term and the key of `body` in a function with the parameter `x`.
    fn written(body: E) -> (String, [u8; 32]) {
        let m = module(vec![
            func("A__f", &["x"], body),
            func("A__g", &[], E::UnitLit),
        ]);
        let mut p = Program::new(&m);
        p.number("A__f");
        p.write();
        (p.written[0].lean.clone(), p.written[0].key)
    }

    #[test]
    fn adr0471_i5_names_of_variables_do_not_matter() {
        let body = |a: &str, b: &str, j: &str| {
            let_(
                a,
                var("x"),
                E::Join {
                    name: j.to_owned(),
                    params: vec![b.to_owned()],
                    body: Box::new(var(b)),
                    cont: Box::new(E::Jump {
                        name: j.to_owned(),
                        args: vec![var(a)],
                    }),
                },
            )
        };
        let (lean, key) = written(body("a", "b", "j"));
        assert_eq!(
            lean,
            "⟨[0], (.let_ 1 (.var 0) (.join 0 [2] (.var 2) (.jump 0 [(.var 1)])))⟩"
        );
        // `x` hides the parameter here.
        assert_eq!(written(body("x", "x", "k")), (lean, key));
    }

    #[test]
    fn adr0471_i5_value_of_a_binding_sees_the_outer_name() {
        let (lean, _) = written(let_("x", var("x"), var("x")));
        assert_eq!(lean, "⟨[0], (.let_ 1 (.var 0) (.var 1))⟩");
        let thunk = E::LetThunk {
            name: "x".to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(var("x")),
            body: Box::new(var("x")),
        };
        assert_eq!(written(thunk).0, "⟨[0], (.thunk 1 (.var 0) (.var 1))⟩");
    }

    #[test]
    fn adr0471_i6_join_body_does_not_see_an_outer_join() {
        let jump = |n: &str| E::Jump {
            name: n.to_owned(),
            args: vec![],
        };
        let join = |body: E, cont: E| E::Join {
            name: "j".to_owned(),
            params: vec![],
            body: Box::new(body),
            cont: Box::new(cont),
        };
        assert_eq!(
            written(join(E::UnitLit, join(jump("j"), jump("j")))).0,
            "⟨[0], (.join 0 [] .unit (.join 1 [] (.jump 1 []) (.jump 1 [])))⟩"
        );
        assert_eq!(written(jump("j")).0, "⟨[0], (.unsupported \"Jump\")⟩");
    }

    #[test]
    fn adr0471_i6_expressions_without_a_meaning_are_unsupported() {
        for (e, want) in [
            (E::Throw(Box::new(var("x"))), "Throw"),
            (E::FloatLit(1.0), "FloatLit"),
            (var("y"), "Var"),
            (app("missing", vec![]), "App"),
            (
                E::BuiltinCall {
                    name: "map".to_owned(),
                    args: vec![var("x")],
                },
                "BuiltinCall",
            ),
        ] {
            assert_eq!(written(e).0, format!("⟨[0], (.unsupported \"{want}\")⟩"));
        }
        let host = |op: &str| E::HostCall {
            eff: None,
            op: op.to_owned(),
            args: vec![],
        };
        assert_eq!(written(host("a")).0, written(host("b")).0);
        assert_ne!(written(host("a")).1, written(host("b")).1);
    }

    #[test]
    fn adr0471_i1_literals_are_exact() {
        let big = E::BigIntLit {
            neg: true,
            words: vec![1, 2],
        };
        assert_eq!(
            written(big).0,
            "⟨[0], (.big (-0x000000000000000020000000000000001))⟩"
        );
        assert_eq!(
            written(E::IntLit(i64::MIN)).0,
            "⟨[0], (.int (-9223372036854775808))⟩"
        );
    }

    /// Each change of an annotation, a constant, or a declaration changes the key.
    #[test]
    fn adr0471_i5_each_part_of_a_function_changes_its_key() {
        let con = E::MakeCon {
            tag: 1,
            ctor_name: "Just".to_owned(),
            fields: vec![E::IntLit(1)],
        };
        let base = || {
            let mut m = module(vec![
                func(
                    "A__f",
                    &["x", "y"],
                    let_("a", con.clone(), app("A__g", vec![var("a")])),
                ),
                func("A__g", &["z"], var("z")),
            ]);
            m.ctors.push(FrontendCtor {
                name: "Just".to_owned(),
                tag: 1,
                arity: 1,
                field_names: vec!["v".to_owned()],
                field_types: vec![ValType::Unknown],
            });
            m
        };
        let key = |m: &FrontendCoreModule| {
            let mut p = Program::new(m);
            let root = p.number("A__f").unwrap();
            p.write();
            let all: Vec<_> = p
                .reached(&[root])
                .iter()
                .map(|w| (w.name.to_owned(), w.key))
                .collect();
            all
        };
        let first = key(&base());
        assert_eq!(first.len(), 2);
        type Change = fn(&mut FrontendCoreModule);
        let changes: [(&str, Change); 14] = [
            ("public", |m| m.funcs[0].is_pub = true),
            ("type", |m| m.funcs[0].param_types[0] = ValType::Scalar),
            ("result", |m| m.funcs[0].ret_type = ValType::Scalar),
            ("constraint", |m| {
                m.funcs[0].constraints.push("c".to_owned())
            }),
            ("erased", |m| {
                m.funcs[0].erased_params.insert(1);
            }),
            ("unique", |m| {
                m.funcs[0].unique_params.insert(1);
            }),
            ("assume", |m| {
                m.funcs[0]
                    .assumes
                    .push(ConstraintPred::GtZero("x".to_owned()))
            }),
            ("inline", |m| m.funcs[0].inline_hint = InlineHint::Never),
            ("caf", |m| {
                m.cafs.push(CafDecl {
                    func: "A__f".to_owned(),
                    origin: None,
                })
            }),
            ("field type", |m| {
                m.ctors[0].field_types[0] = ValType::Scalar
            }),
            ("purity", |m| match &mut m.funcs[0].body {
                E::Let { purity, .. } => *purity = Some(Purity::TotalPure),
                _ => unreachable!(),
            }),
            ("tail", |m| match &mut m.funcs[0].body {
                E::Let { body, .. } => match &mut **body {
                    E::App { is_tail, .. } => *is_tail = true,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            }),
            ("constant", |m| match &mut m.funcs[0].body {
                E::Let { value, .. } => match &mut **value {
                    E::MakeCon { fields, .. } => fields[0] = E::IntLit(2),
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            }),
            ("used function", |m| m.funcs[1].body = E::IntLit(3)),
        ];
        let mut keys = vec![first];
        for (what, change) in changes {
            let mut m = base();
            change(&mut m);
            let k = key(&m);
            assert!(!keys.contains(&k), "{what}");
            keys.push(k);
        }
        // An unrelated function does not.
        let mut m = base();
        m.funcs.insert(0, func("A__h", &[], E::UnitLit));
        assert_eq!(key(&m), keys[0]);
    }

    #[test]
    fn adr0471_i5_places_of_cycles_do_not_matter() {
        let thunk = |mode| E::LetThunk {
            name: "a".to_owned(),
            cycle_mode: mode,
            value: Box::new(E::UnitLit),
            body: Box::new(var("a")),
        };
        let at = |n| written(thunk(CycleMode::BlackholeAt(OriginId(n)))).1;
        assert_eq!(at(1), at(2));
        assert_ne!(at(1), written(thunk(CycleMode::Blackhole)).1);
    }

    #[test]
    fn adr0471_i1_program_lists_the_functions_from_the_roots() {
        let m = module(vec![
            func("A__h", &[], E::UnitLit),
            func("end", &[], app("A__h", vec![])),
            func("A__f", &["x"], app("end", vec![])),
            func("A__unused", &[], E::UnitLit),
        ]);
        let mut p = Program::new(&m);
        assert_eq!(p.number("A__f"), Some(0));
        assert_eq!(p.number("A__none"), None);
        p.write();
        assert_eq!(
            p.lean(),
            "import Mimoid.Syntax\n\
             set_option maxRecDepth 1000000\n\
             namespace Prog\n\
             def A__f : Mimoid.FnName := 0\n\
             def «end» : Mimoid.FnName := 1\n\
             def A__h : Mimoid.FnName := 2\n\
             def f0 : Mimoid.Fn := ⟨[0], (.app 1 [])⟩\n\
             def f1 : Mimoid.Fn := ⟨[], (.app 2 [])⟩\n\
             def f2 : Mimoid.Fn := ⟨[], .unit⟩\n\
             def program : Mimoid.Program := Mimoid.Program.ofList [f0, f1, f2]\n\
             end Prog\n"
        );
    }

    /// The Lean files that come with mimoid have every operation and every form that this writes.
    #[test]
    fn adr0471_i6_lean_syntax_has_every_operation() {
        let syntax = library::MODULES
            .iter()
            .find(|(n, _)| *n == "Mimoid.Syntax")
            .unwrap()
            .1;
        let words: HashSet<&str> = syntax
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .collect();
        for op in ALL_OPS {
            assert!(words.contains(op_name(*op).as_str()), "{}", op_name(*op));
        }
        for form in [
            "var",
            "int",
            "big",
            "bool",
            "str",
            "unit",
            "let_",
            "thunk",
            "letrec",
            "force",
            "join",
            "jump",
            "prim",
            "con",
            "case",
            "ite",
            "app",
            "clo",
            "call",
            "assume",
            "unsupported",
            "gtZero",
            "geZero",
            "neZero",
            "wrap64",
            "exact",
            "unresolved",
            "ofList",
        ] {
            assert!(words.contains(form), "{form}");
        }
    }

    /// The operations that a frontend may use.
    const ALL_OPS: &[PrimOp] = &[
        PrimOp::Add,
        PrimOp::Sub,
        PrimOp::Mul,
        PrimOp::Div,
        PrimOp::Mod,
        PrimOp::Neg,
        PrimOp::Eq,
        PrimOp::Ne,
        PrimOp::Lt,
        PrimOp::Le,
        PrimOp::Gt,
        PrimOp::Ge,
        PrimOp::Append,
        PrimOp::StrEq,
        PrimOp::BitAnd,
        PrimOp::BitOr,
        PrimOp::BitXor,
        PrimOp::BitNot,
        PrimOp::Shl,
        PrimOp::AShr,
        PrimOp::LShr,
        PrimOp::UDiv,
        PrimOp::UMod,
        PrimOp::ULt,
        PrimOp::ULe,
        PrimOp::UGt,
        PrimOp::UGe,
        PrimOp::FAdd,
        PrimOp::FSub,
        PrimOp::FMul,
        PrimOp::FDiv,
        PrimOp::FNeg,
        PrimOp::FSqrt,
        PrimOp::FAbs,
        PrimOp::FEq,
        PrimOp::FNe,
        PrimOp::FLt,
        PrimOp::FLe,
        PrimOp::FGt,
        PrimOp::FGe,
        PrimOp::IntToFloat,
        PrimOp::FloatToInt,
        PrimOp::FRound32,
        PrimOp::FloatToBits,
        PrimOp::BitsToFloat,
        PrimOp::StrLen,
        PrimOp::StrByteAt,
        PrimOp::CharToStr,
        PrimOp::IntToStr,
        PrimOp::StrSlice,
        PrimOp::RefNew,
        PrimOp::RefGet,
        PrimOp::RefSet,
        PrimOp::ArrayNew,
        PrimOp::ArrayLen,
        PrimOp::ArrayGet,
        PrimOp::ArraySet,
        PrimOp::ArrayUnshare,
        PrimOp::BytesNew,
        PrimOp::BytesLen,
        PrimOp::BytesGet,
        PrimOp::BytesSet,
        PrimOp::BytesCopy,
        PrimOp::BytesGetU32,
        PrimOp::BytesSetU32,
        PrimOp::BytesFill,
        PrimOp::ExactIsSmall,
        PrimOp::ExactSmallVal,
        PrimOp::ExactFromSmall,
    ];
}
