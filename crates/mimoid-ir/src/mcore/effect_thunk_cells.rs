//! The functions that keep the cell of an effectful thunk when its evaluation is suspended
//! (ADR 0472).
//!
//! `__EtBusy` counts the computations that can still finish the evaluation. `__EffYield` has a list
//! of tokens, one for each suspended evaluation. A token can be released once.

use super::effect_thunks::{
    Build, TAG_ET_DONE, TAG_ET_TODO, case, get, internal_func, let_effect, prim, set, vars,
};
use super::effects::{TAG_EFF_DONE, TAG_EFF_YIELD, insert_internal_ctor};
use super::*;

const TAG_ET_NIL: u32 = 0x4554_4E49;
const TAG_ET_CONS: u32 = 0x4554_434F;

const LIST: ValType = ValType::HeapPtr;
const BOUNCE: ValType = ValType::HeapPtr;
const CONT: ValType = ValType::HeapPtr;
const ANY: ValType = ValType::Unknown;

pub(super) fn no_tokens(syms: &mut SymTable) -> CoreExpr {
    CoreExpr::MakeCon {
        tag: TAG_ET_NIL,
        ctor_name: syms.intern("__EtNil"),
        fields: Vec::new(),
    }
}

struct Suspend<'a> {
    b: Build<'a>,
    keyed: bool,
}

impl Suspend<'_> {
    fn var(&mut self, name: &str) -> SymId {
        self.b.syms.intern_owned(format!("__et_{name}"))
    }

    fn func(
        &mut self,
        name: &str,
        params: &[(&str, ValType)],
        ret: ValType,
        body: CoreExpr,
    ) -> CoreFunc {
        let params = params
            .iter()
            .map(|(p, ty)| (format!("__et_{p}"), *ty))
            .collect();
        internal_func(name.to_owned(), params, ret, body)
    }

    fn cons(&mut self, token: SymId, next: CoreExpr) -> CoreExpr {
        let fields = vec![CoreExpr::Var(token), next];
        self.b.con("__EtCons", TAG_ET_CONS, fields)
    }

    /// `case list of { Nil -> nil; Cons tok next -> cons }`
    fn by_list(&mut self, nil: CoreExpr, cons: CoreExpr) -> CoreExpr {
        let [list, tok, next] = ["list", "tok", "next"].map(|n| self.var(n));
        let alts = vec![
            self.b.alt("__EtNil", TAG_ET_NIL, vec![], nil),
            self.b.alt("__EtCons", TAG_ET_CONS, vec![tok, next], cons),
        ];
        case(CoreExpr::Var(list), alts)
    }

    /// `b` with another end, or another continuation and other tokens.
    fn by_bounce(&mut self, on_done: CoreExpr, cont: CoreExpr, tokens: CoreExpr) -> CoreExpr {
        let [b, x, op, key, args, k, busy] =
            ["b", "x", "op", "key", "args", "k", "busy"].map(|n| self.var(n));
        let head: Vec<SymId> = [op]
            .into_iter()
            .chain(self.keyed.then_some(key))
            .chain([args])
            .collect();
        let fields = vars(&head).into_iter().chain([cont, tokens]).collect();
        let again = self.b.con("__EffYield", TAG_EFF_YIELD, fields);
        let bindings = head.into_iter().chain([k, busy]).collect();
        let alts = vec![
            self.b.alt("__EffDone", TAG_EFF_DONE, vec![x], on_done),
            self.b.alt("__EffYield", TAG_EFF_YIELD, bindings, again),
        ];
        case(CoreExpr::Var(b), alts)
    }

    fn closure(&mut self, func: &str, captures: &[SymId]) -> CoreExpr {
        CoreExpr::Closure {
            func: self.b.syms.intern(func),
            captures: vars(captures),
        }
    }

    fn done(&mut self) -> CoreExpr {
        let x = self.var("x");
        self.b
            .con("__EffDone", TAG_EFF_DONE, vec![CoreExpr::Var(x)])
    }

    fn resumed(&mut self) -> CoreExpr {
        let [k, rv] = ["k", "rv"].map(|n| self.var(n));
        CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(k)),
            args: vec![CoreExpr::Var(rv)],
            is_tail: false,
        }
    }

    /// The evaluation of `cell` gave `b`.
    fn settle(&mut self) -> CoreFunc {
        let [cell, k, busy, tok] = ["cell", "k", "busy", "tok"].map(|n| self.var(n));
        let done = self.done();
        let cont = self.closure("__et_resume", &[k, cell]);
        let tokens = self.cons(tok, CoreExpr::Var(busy));
        let held = self.b.done(CoreExpr::Var(cell));
        let token = prim(PrimOp::RefNew, vec![held]);
        let CoreExpr::Case {
            scrutinee,
            mut alts,
            default,
        } = self.by_bounce(done, cont, tokens)
        else {
            unreachable!("by_bounce gives a case")
        };
        if let Some(suspended) = alts.last_mut() {
            let body = std::mem::replace(&mut suspended.body, CoreExpr::UnitLit);
            suspended.body = let_effect(tok, token, body);
        }
        let body = CoreExpr::Case {
            scrutinee,
            alts,
            default,
        };
        self.func("__et_settle", &[("b", BOUNCE), ("cell", ANY)], BOUNCE, body)
    }

    /// Runs the rest of the evaluation of `cell`.
    fn resume(&mut self) -> CoreFunc {
        let [cell, b] = ["cell", "b"].map(|n| self.var(n));
        let hold = self.b.call("__et_hold", vec![CoreExpr::Var(cell)]);
        let settle = self.b.call("__et_settle", vars(&[b, cell]));
        let run = let_effect(b, self.resumed(), settle);
        let body = self.b.seq(hold, run);
        let params = [("k", CONT), ("cell", ANY), ("rv", ANY)];
        self.func("__et_resume", &params, BOUNCE, body)
    }

    fn release(&mut self) -> CoreFunc {
        let [tok, next, cell, x] = ["tok", "next", "cell", "x"].map(|n| self.var(n));
        let used = self.b.todo();
        let drop = self.b.call("__et_drop", vec![CoreExpr::Var(cell)]);
        let drop = self.b.seq(drop, CoreExpr::UnitLit);
        let drop = self.b.seq(set(tok, used), drop);
        let alts = vec![
            self.b.alt("__EtDone", TAG_ET_DONE, vec![cell], drop),
            self.b
                .alt("__EtTodo", TAG_ET_TODO, vec![x], CoreExpr::UnitLit),
        ];
        let rest = CoreExpr::App {
            func: self.b.syms.intern("__et_release"),
            args: vec![CoreExpr::Var(next)],
            is_tail: true,
        };
        let step = self.b.seq(case(get(tok), alts), rest);
        let body = self.by_list(CoreExpr::UnitLit, step);
        self.func("__et_release", &[("list", LIST)], ANY, body)
    }

    fn append(&mut self) -> CoreFunc {
        let [tok, next, list2] = ["tok", "next", "list2"].map(|n| self.var(n));
        let rest = self.b.call("__et_append", vars(&[next, list2]));
        let cons = self.cons(tok, rest);
        let body = self.by_list(CoreExpr::Var(list2), cons);
        self.func(
            "__et_append",
            &[("list", LIST), ("list2", LIST)],
            LIST,
            body,
        )
    }

    /// A clause that suspended the tokens in `list` gave `b`. An operation of the clause takes them
    /// along, because the outer clause can drop the rest of this one.
    fn finish(&mut self) -> CoreFunc {
        let [list, k, busy] = ["list", "k", "busy"].map(|n| self.var(n));
        let release = self.b.call("__et_release", vec![CoreExpr::Var(list)]);
        let done = self.done();
        let done = self.b.seq(release, done);
        let cont = self.closure("__et_finish_rest", &[k, list]);
        let tokens = self.b.call("__et_append", vars(&[list, busy]));
        let body = self.by_bounce(done, cont, tokens);
        self.func(
            "__et_finish",
            &[("b", BOUNCE), ("list", LIST)],
            BOUNCE,
            body,
        )
    }

    fn finish_rest(&mut self) -> CoreFunc {
        let list = self.var("list");
        let b = self.resumed();
        let body = self.b.call("__et_finish", vec![b, CoreExpr::Var(list)]);
        let params = [("k", CONT), ("list", LIST), ("rv", ANY)];
        self.func("__et_finish_rest", &params, BOUNCE, body)
    }
}

pub(super) fn add_suspend_helpers(
    lifted: &mut Vec<CoreFunc>,
    syms: &mut SymTable,
    ctors: &mut SymIdMap<CtorInfo>,
    keyed: bool,
) {
    insert_internal_ctor(syms, ctors, "__EtNil", TAG_ET_NIL, &[], &[]);
    insert_internal_ctor(
        syms,
        ctors,
        "__EtCons",
        TAG_ET_CONS,
        &["token", "next"],
        &[ANY, LIST],
    );
    let mut s = Suspend {
        b: Build {
            syms,
            fresh: &mut 0,
        },
        keyed,
    };
    lifted.extend([
        s.settle(),
        s.resume(),
        s.release(),
        s.append(),
        s.finish(),
        s.finish_rest(),
    ]);
}
