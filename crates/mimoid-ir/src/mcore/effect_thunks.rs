//! Thunks whose evaluation performs an effect (ADR 0472).
//!
//! Such a thunk becomes a cell and a function. A request calls the function, so the effect analysis
//! finds the `Perform` at the place of the request and gives it to the clause in force there.

use super::effect_thunk_outside::stop_outside_handlers;
use super::effect_thunk_resumes::capture_resumptions;
use super::*;

pub(super) const TAG_ET_TODO: u32 = 0x4554_5444;
pub(super) const TAG_ET_BUSY: u32 = 0x4554_4253;
pub(super) const TAG_ET_DONE: u32 = 0x4554_444E;
const TAG_ET_SITE: u32 = 0x4555_0000;
const VALUE_PREFIX: &str = "__et_v_";
const CELL_PREFIX: &str = "__et_c_";

/// The program has effectful thunks, which `lower_effect_thunks` made into cells.
#[derive(Clone)]
pub(super) struct EffectThunks {
    /// Whether the program can request a thunk again after an exception left its evaluation.
    pub(super) catches: bool,
    /// The variables with the resumption of a clause.
    pub(super) resumptions: BTreeSet<SymId>,
}

/// Whether the program itself asked for the continuation of `h` as a value.
pub(super) fn has_raw_kont(h: &CoreHandler, resumptions: &BTreeSet<SymId>) -> bool {
    h.kind == HandlerKind::CaptureCont && h.params.iter().all(|p| !resumptions.contains(p))
}

/// The cell of the thunk whose evaluated value `bound` names.
pub(super) fn cell_of_value(bound: SymId, syms: &mut SymTable) -> Option<SymId> {
    let cell = format!(
        "{CELL_PREFIX}{}",
        syms.resolve(bound).strip_prefix(VALUE_PREFIX)?
    );
    Some(syms.intern_owned(cell))
}

pub(super) struct Build<'a> {
    pub(super) syms: &'a mut SymTable,
    pub(super) fresh: &'a mut usize,
}

impl Build<'_> {
    pub(super) fn fresh(&mut self, prefix: &str) -> SymId {
        let id = *self.fresh;
        *self.fresh += 1;
        self.syms.intern_owned(format!("{prefix}{id}"))
    }

    pub(super) fn con(&mut self, name: &str, tag: u32, fields: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::MakeCon {
            tag,
            ctor_name: self.syms.intern(name),
            fields,
        }
    }

    pub(super) fn alt(
        &mut self,
        name: &str,
        tag: u32,
        bindings: Vec<SymId>,
        body: CoreExpr,
    ) -> CoreAlt {
        CoreAlt {
            tag,
            ctor_name: self.syms.intern(name),
            bindings,
            body,
        }
    }

    pub(super) fn call(&mut self, func: &str, args: Vec<CoreExpr>) -> CoreExpr {
        CoreExpr::App {
            func: self.syms.intern(func),
            args,
            is_tail: false,
        }
    }

    pub(super) fn todo(&mut self) -> CoreExpr {
        self.con("__EtTodo", TAG_ET_TODO, vec![CoreExpr::IntLit(0)])
    }

    pub(super) fn busy(&mut self, holders: CoreExpr) -> CoreExpr {
        self.con("__EtBusy", TAG_ET_BUSY, vec![holders])
    }

    pub(super) fn done(&mut self, value: CoreExpr) -> CoreExpr {
        self.con("__EtDone", TAG_ET_DONE, vec![value])
    }

    pub(super) fn seq(&mut self, first: CoreExpr, then: CoreExpr) -> CoreExpr {
        let_effect(self.fresh("__et_u_"), first, then)
    }

    /// `body`, with `cleanup` before an exception leaves it.
    fn on_throw(&mut self, body: CoreExpr, cleanup: CoreExpr) -> CoreExpr {
        let catch_var = self.fresh("__et_e_");
        let handler = self.seq(cleanup, CoreExpr::Throw(Box::new(CoreExpr::Var(catch_var))));
        CoreExpr::TryCatch {
            body: Box::new(body),
            catch_var,
            handler: Box::new(handler),
        }
    }
}

pub(super) fn let_effect(name: SymId, value: CoreExpr, body: CoreExpr) -> CoreExpr {
    CoreExpr::Let {
        name,
        value: Box::new(value),
        body: Box::new(body),
        purity: Purity::MutOrHostEffect,
    }
}

pub(super) fn case(scrutinee: CoreExpr, alts: Vec<CoreAlt>) -> CoreExpr {
    CoreExpr::Case {
        scrutinee: Box::new(scrutinee),
        alts,
        default: None,
    }
}

/// The only integer operations that this pass makes are on the number of holders. It is at most the
/// number of suspended computations in memory, so 64 bits hold it.
pub(super) fn prim(op: PrimOp, args: Vec<CoreExpr>) -> CoreExpr {
    let kind = if op.has_int_kind() {
        IntKind::Wrap64
    } else {
        IntKind::Unresolved
    };
    CoreExpr::Prim { op, kind, args }
}

pub(super) fn set(cell: SymId, state: CoreExpr) -> CoreExpr {
    prim(PrimOp::RefSet, vec![CoreExpr::Var(cell), state])
}

pub(super) fn get(cell: SymId) -> CoreExpr {
    prim(PrimOp::RefGet, vec![CoreExpr::Var(cell)])
}

pub(super) fn vars(names: &[SymId]) -> Vec<CoreExpr> {
    names.iter().copied().map(CoreExpr::Var).collect()
}

pub(super) fn internal_func(
    name: String,
    params: Vec<(String, ValType)>,
    ret_type: ValType,
    body: CoreExpr,
) -> CoreFunc {
    let (params, param_types) = params.into_iter().unzip();
    CoreFunc {
        name,
        is_pub: false,
        params,
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::MutOrHostEffect,
        body,
    }
}

pub(super) fn take(e: &mut CoreExpr) -> CoreExpr {
    std::mem::replace(e, CoreExpr::UnitLit)
}

pub(super) fn free_vars<'a>(exprs: impl IntoIterator<Item = &'a CoreExpr>) -> BTreeSet<SymId> {
    exprs.into_iter().fold(BTreeSet::new(), |mut out, e| {
        collect_free_vars(e, &mut out);
        out
    })
}

pub(super) fn program_has(program: &CoreProgram, mut test: impl FnMut(&CoreExpr) -> bool) -> bool {
    let mut found = false;
    for f in &program.funcs {
        walk_exprs(&f.body, &mut |e| found = found || test(e));
    }
    found
}

/// A member of a `LetRec` that is evaluated at a request.
fn is_lazy_member(b: &CoreRecBinding) -> bool {
    b.cycle_mode.is_blackhole() && !matches!(b.value, CoreExpr::Closure { .. })
}

type Thunks = BTreeSet<SymId>;

/// A place that can hold a thunk which no one requested yet.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Var(SymId),
    Result(SymId),
    /// A field of a constructor, by its position.
    Field(SymId, usize),
    Label(SymId),
    /// A mutable cell or an element of an array.
    Memory,
    ClosureArg,
    ClosureResult,
    /// An argument of an operation, by its position.
    Operand(SymId, usize),
    /// What a clause gives back to an operation.
    Answer,
    /// What a handler gives, also to the `Resume` of its clauses.
    Handled,
    Thrown,
}

/// Which thunks are effectful, and where they can go without a request.
///
/// A place that is too coarse has a cost. A request that cannot perform would then perform outside
/// every handler, which is a compile error.
#[derive(Default)]
struct Flow {
    effectful: Thunks,
    funcs: BTreeSet<SymId>,
    places: BTreeMap<Place, Thunks>,
    closures_perform: bool,
    /// The variables with the resumption of a clause.
    resumptions: BTreeSet<SymId>,
    changed: bool,
}

impl Flow {
    fn of_program(program: &CoreProgram, resumptions: &BTreeSet<SymId>) -> Self {
        let funcs: Vec<(SymId, &CoreFunc)> = program
            .funcs
            .iter()
            .filter_map(|f| Some((program.syms.get(&f.name)?, f)))
            .collect();
        let params: BTreeMap<SymId, Vec<SymId>> = funcs
            .iter()
            .map(|(id, f)| {
                let params = f.params.iter().filter_map(|p| program.syms.get(p));
                (*id, params.collect())
            })
            .collect();
        let mut flow = Self {
            resumptions: resumptions.clone(),
            ..Self::default()
        };
        loop {
            flow.changed = false;
            for (id, f) in &funcs {
                if !flow.funcs.contains(id) && flow.performs(&f.body) {
                    flow.funcs.insert(*id);
                    flow.changed = true;
                }
                walk_exprs(&f.body, &mut |e| flow.visit(e, &params));
                flow.put(Place::Result(*id), flow.of(&f.body));
            }
            if !flow.changed {
                return flow;
            }
        }
    }

    fn at(&self, place: Place) -> Thunks {
        self.places.get(&place).cloned().unwrap_or_default()
    }

    /// The thunks that `e` can give without a request.
    fn of(&self, e: &CoreExpr) -> Thunks {
        match e {
            CoreExpr::Var(v) if self.effectful.contains(v) => [*v].into(),
            CoreExpr::Var(v) => self.at(Place::Var(*v)),
            CoreExpr::Let { body, .. }
            | CoreExpr::LetThunk { body, .. }
            | CoreExpr::LetRec { body, .. }
            | CoreExpr::Assume { body, .. } => self.of(body),
            CoreExpr::If {
                then_br: one,
                else_br: other,
                ..
            }
            | CoreExpr::TryCatch {
                body: one,
                handler: other,
                ..
            }
            | CoreExpr::Join {
                body: one,
                cont: other,
                ..
            } => &self.of(one) | &self.of(other),
            CoreExpr::Case { alts, default, .. } => alts
                .iter()
                .map(|a| &a.body)
                .chain(default.as_deref())
                .flat_map(|body| self.of(body))
                .collect(),
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => handlers
                .iter()
                .map(|h| &h.body)
                .chain([ret.as_ref().map_or(&**body, |(_, ret)| ret)])
                .flat_map(|body| self.of(body))
                .collect(),
            CoreExpr::App { func, .. } => self.at(Place::Result(*func)),
            CoreExpr::CallClosure { closure, .. } if self.is_resumption(closure) => {
                self.at(Place::Handled)
            }
            CoreExpr::CallClosure { .. } => self.at(Place::ClosureResult),
            CoreExpr::Perform { .. } => self.at(Place::Answer),
            CoreExpr::RecordGet { label, .. } => self.at(Place::Label(*label)),
            CoreExpr::Prim {
                op: PrimOp::RefGet | PrimOp::ArrayGet,
                ..
            } => self.at(Place::Memory),
            CoreExpr::Resume(_) => self.at(Place::Handled),
            // The value of a jump is one of the `Join`.
            _ => Thunks::new(),
        }
    }

    fn is_resumption(&self, closure: &CoreExpr) -> bool {
        matches!(closure, CoreExpr::Var(v) if self.resumptions.contains(v))
    }

    fn performs(&self, e: &CoreExpr) -> bool {
        let mut found = false;
        walk_exprs(e, &mut |x| {
            found = found
                || match x {
                    CoreExpr::Perform { .. } => true,
                    CoreExpr::App { func, .. } => self.funcs.contains(func),
                    CoreExpr::CallClosure { closure, .. } => {
                        self.closures_perform || self.is_resumption(closure)
                    }
                    CoreExpr::Force(thunk) => !self.of(thunk).is_empty(),
                    _ => false,
                };
        });
        found
    }

    /// Whether the evaluation of a thunk with the value `e` performs an effect.
    fn evaluation_performs(&self, e: &CoreExpr) -> bool {
        self.performs(e) || !self.of(e).is_empty()
    }

    fn put(&mut self, place: Place, thunks: Thunks) {
        if thunks.is_empty() {
            return;
        }
        let held = self.places.entry(place).or_default();
        let before = held.len();
        held.extend(thunks);
        self.changed |= held.len() != before;
    }

    fn bind<'e>(
        &mut self,
        names: impl IntoIterator<Item = &'e SymId>,
        values: impl IntoIterator<Item = &'e CoreExpr>,
    ) {
        for (name, value) in names.into_iter().zip(values) {
            self.put(Place::Var(*name), self.of(value));
        }
    }

    fn mark(&mut self, name: SymId) {
        self.changed |= self.effectful.insert(name);
    }

    fn visit(&mut self, e: &CoreExpr, params: &BTreeMap<SymId, Vec<SymId>>) {
        match e {
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value,
                ..
            } => {
                if !cycle_mode.is_blackhole() {
                    self.bind([name], [&**value]);
                } else if !self.effectful.contains(name) && self.evaluation_performs(value) {
                    self.mark(*name);
                }
            }
            CoreExpr::LetRec { bindings, .. } => {
                let lazy = || bindings.iter().filter(|b| is_lazy_member(b));
                if lazy()
                    .any(|b| self.effectful.contains(&b.name) || self.evaluation_performs(&b.value))
                {
                    lazy().for_each(|b| self.mark(b.name));
                }
                for b in bindings.iter().filter(|b| !b.cycle_mode.is_blackhole()) {
                    self.bind([&b.name], [&b.value]);
                }
            }
            CoreExpr::Let { name, value, .. } => self.bind([name], [&**value]),
            CoreExpr::App { func, args, .. } => {
                self.bind(params.get(func).into_iter().flatten(), args);
            }
            CoreExpr::Closure { func, captures } => {
                if self.funcs.contains(func) && !self.closures_perform {
                    self.closures_perform = true;
                    self.changed = true;
                }
                let params = params.get(func).map_or(&[][..], Vec::as_slice);
                self.bind(params, captures);
                for p in params.get(captures.len()..).unwrap_or_default() {
                    self.put(Place::Var(*p), self.at(Place::ClosureArg));
                }
                self.put(Place::ClosureResult, self.at(Place::Result(*func)));
            }
            CoreExpr::CallClosure { closure, args, .. } => {
                let place = if self.is_resumption(closure) {
                    Place::Answer
                } else {
                    Place::ClosureArg
                };
                for a in args {
                    self.put(place, self.of(a));
                }
            }
            CoreExpr::MakeCon {
                ctor_name, fields, ..
            } => {
                for (i, field) in fields.iter().enumerate() {
                    self.put(Place::Field(*ctor_name, i), self.of(field));
                }
            }
            CoreExpr::Case { alts, .. } => {
                for a in alts {
                    for (i, name) in a.bindings.iter().enumerate() {
                        self.put(Place::Var(*name), self.at(Place::Field(a.ctor_name, i)));
                    }
                }
            }
            CoreExpr::Join {
                name, params, cont, ..
            } => walk_exprs(cont, &mut |e| match e {
                CoreExpr::Jump { name: to, args } if to == name => self.bind(params, args),
                _ => {}
            }),
            CoreExpr::Prim {
                op: PrimOp::RefNew | PrimOp::RefSet | PrimOp::ArrayNew | PrimOp::ArraySet,
                args,
                ..
            } => {
                for a in args {
                    self.put(Place::Memory, self.of(a));
                }
            }
            CoreExpr::RecordMake { fields } => {
                for (label, value) in fields {
                    self.put(Place::Label(*label), self.of(value));
                }
            }
            CoreExpr::RecordSet { label, value, .. } => {
                self.put(Place::Label(*label), self.of(value));
            }
            CoreExpr::Resume(value) => self.put(Place::Answer, self.of(value)),
            CoreExpr::Throw(value) => self.put(Place::Thrown, self.of(value)),
            CoreExpr::TryCatch { catch_var, .. } => {
                self.put(Place::Var(*catch_var), self.at(Place::Thrown));
            }
            CoreExpr::Perform { op, args, .. } => {
                for (i, a) in args.iter().enumerate() {
                    self.put(Place::Operand(*op, i), self.of(a));
                }
            }
            CoreExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                for h in handlers {
                    for (i, p) in h.params.iter().enumerate() {
                        self.put(Place::Var(*p), self.at(Place::Operand(h.op, i)));
                    }
                }
                self.put(Place::Handled, self.of(e));
                if let Some((name, _)) = ret {
                    self.bind([name], [&**body]);
                }
                if handlers.iter().any(|h| has_raw_kont(h, &self.resumptions)) {
                    // Such a clause resumes with a closure call.
                    self.put(Place::Answer, self.at(Place::ClosureArg));
                    self.put(Place::ClosureResult, self.at(Place::Handled));
                }
            }
            _ => {}
        }
    }
}

/// Gives each variable of the program its own name, so that the analysis can use names.
fn name_apart(program: &mut CoreProgram, fresh: &mut usize) {
    let syms = &mut program.syms;
    let mut seen: BTreeSet<SymId> = program.funcs.iter().map(|f| syms.intern(&f.name)).collect();
    for f in &mut program.funcs {
        for p in &mut f.params {
            let old = syms.intern(p);
            if seen.insert(old) {
                continue;
            }
            let new = Build { syms, fresh }.fresh(&format!("{p}__et_"));
            seen.insert(new);
            f.body = rename_var_in_expr(take(&mut f.body), syms, old, new);
            syms.resolve(new).clone_into(p);
        }
        f.body = uniquify_binders(take(&mut f.body), &mut seen, syms, fresh);
    }
}

/// Makes cells of the effectful thunks. A program without one does not change.
pub(super) fn lower_effect_thunks(
    program: &mut CoreProgram,
    fresh: &mut usize,
) -> Option<EffectThunks> {
    let resumptions = capture_resumptions(program, fresh);
    let is_lazy = |e: &CoreExpr| match e {
        CoreExpr::LetThunk { cycle_mode, .. } => cycle_mode.is_blackhole(),
        CoreExpr::LetRec { bindings, .. } => bindings.iter().any(is_lazy_member),
        _ => false,
    };
    // Variables that share a name only add to the result here, so this test needs no copy.
    if !program_has(program, is_lazy)
        || Flow::of_program(program, &resumptions).effectful.is_empty()
    {
        return None;
    }
    let before = (program.clone(), *fresh);
    name_apart(program, fresh);
    let flow = Flow::of_program(program, &resumptions);
    if flow.effectful.is_empty() {
        (*program, *fresh) = before;
        return None;
    }
    let catches = program_has(program, |e| matches!(e, CoreExpr::TryCatch { .. }));
    let CoreProgram {
        syms, ctors, funcs, ..
    } = program;
    for (name, tag, field) in [
        ("__EtTodo", TAG_ET_TODO, "u"),
        ("__EtBusy", TAG_ET_BUSY, "holders"),
        ("__EtDone", TAG_ET_DONE, "val"),
    ] {
        insert_internal_ctor(syms, ctors, name, tag, &[field], &[ValType::Unknown]);
    }
    let sites: BTreeMap<SymId, Site> = flow
        .effectful
        .iter()
        .enumerate()
        .map(|(index, &thunk)| {
            let eval = format!("__et_eval_{index}_{}", syms.resolve(thunk));
            let site = Site {
                index,
                eval: syms.intern_owned(eval),
                ctor: syms.intern_owned(format!("__EtThunk{index}")),
                params: Vec::new(),
            };
            (thunk, site)
        })
        .collect();
    let mut rw = Rewrite {
        flow: &flow,
        top: funcs.iter().map(|f| syms.intern(&f.name)).collect(),
        sites,
        catches,
        lifted: Vec::new(),
        dispatchers: BTreeMap::new(),
        b: Build { syms, fresh },
    };
    for f in funcs.iter_mut() {
        f.body = rw.expr(take(&mut f.body));
    }
    let dispatchers = std::mem::take(&mut rw.dispatchers);
    let by_tag: BTreeSet<SymId> = dispatchers.values().copied().collect();
    for (thunks, name) in dispatchers {
        let f = rw.dispatcher(&thunks, name);
        rw.lifted.push(f);
    }
    let Rewrite { sites, lifted, .. } = rw;
    for site in sites.values() {
        let fields: Vec<&str> = site.params.iter().map(|p| syms.resolve(*p)).collect();
        let info = CtorInfo {
            tag: site.tag(),
            arity: fields.len(),
            field_types: vec![ValType::Unknown; fields.len()],
            field_names: fields.into_iter().map(str::to_owned).collect(),
        };
        ctors.insert(site.ctor, info);
    }
    funcs.extend(lifted);
    for f in funcs.iter_mut() {
        f.body = order_operands(take(&mut f.body), &mut Build { syms, fresh });
    }
    program.rebuild_func_index();
    stop_outside_handlers(program, &by_tag, fresh);
    let syms = &mut program.syms;
    let holders = holder_functions(&mut Build { syms, fresh });
    program.funcs.extend(holders);
    program.rebuild_func_index();
    Some(EffectThunks {
        catches,
        resumptions,
    })
}

struct Site {
    index: usize,
    eval: SymId,
    ctor: SymId,
    /// The cells of the group, then the captures.
    params: Vec<SymId>,
}

impl Site {
    fn tag(&self) -> u32 {
        TAG_ET_SITE + u32::try_from(self.index).expect("fewer thunks than tags")
    }
}

struct Rewrite<'a> {
    flow: &'a Flow,
    top: BTreeSet<SymId>,
    sites: BTreeMap<SymId, Site>,
    catches: bool,
    lifted: Vec<CoreFunc>,
    dispatchers: BTreeMap<Thunks, SymId>,
    b: Build<'a>,
}

impl Rewrite<'_> {
    fn expr(&mut self, e: CoreExpr) -> CoreExpr {
        match e {
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value,
                body,
            } if self.sites.contains_key(&name) => self.group(
                vec![CoreRecBinding {
                    name,
                    cycle_mode,
                    value: *value,
                }],
                *body,
            ),
            CoreExpr::LetRec { bindings, body }
                if bindings.iter().any(|b| self.sites.contains_key(&b.name)) =>
            {
                self.group(bindings, *body)
            }
            CoreExpr::Force(thunk) => self.request(*thunk),
            other => map_expr_children(other, &mut |c| self.expr(c)),
        }
    }

    fn request(&mut self, thunk: CoreExpr) -> CoreExpr {
        if let CoreExpr::Var(v) = thunk
            && let Some(site) = self.sites.get(&v)
        {
            // The cells and the captures are in scope wherever the name is.
            return CoreExpr::App {
                func: site.eval,
                args: vars(&site.params),
                is_tail: false,
            };
        }
        let thunks = self.flow.of(&thunk);
        if thunks.is_empty() {
            return CoreExpr::Force(Box::new(self.expr(thunk)));
        }
        let thunk = match thunk {
            // A request in a branch can know its thunk, and then it needs no constructor.
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                return CoreExpr::If {
                    cond: Box::new(self.expr(*cond)),
                    then_br: Box::new(self.request(*then_br)),
                    else_br: Box::new(self.request(*else_br)),
                };
            }
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                return CoreExpr::Case {
                    scrutinee: Box::new(self.expr(*scrutinee)),
                    alts: alts
                        .into_iter()
                        .map(|a| CoreAlt {
                            body: self.request(a.body),
                            ..a
                        })
                        .collect(),
                    default: default.map(|d| Box::new(self.request(*d))),
                };
            }
            other => self.expr(other),
        };
        let name = format!("__et_force_{}", self.dispatchers.len());
        let syms = &mut *self.b.syms;
        let func = *self
            .dispatchers
            .entry(thunks)
            .or_insert_with(|| syms.intern_owned(name));
        CoreExpr::App {
            func,
            args: vec![thunk],
            is_tail: false,
        }
    }

    /// The function that requests a value that can be one of `thunks`.
    fn dispatcher(&mut self, thunks: &Thunks, name: SymId) -> CoreFunc {
        let x = self.b.syms.intern("__et_x");
        let alts = thunks
            .iter()
            .map(|t| {
                let site = &self.sites[t];
                let bindings: Vec<SymId> = (0..site.params.len())
                    .map(|i| {
                        let name = format!("__et_d_{}_{i}", site.index);
                        self.b.syms.intern_owned(name)
                    })
                    .collect();
                CoreAlt {
                    tag: site.tag(),
                    ctor_name: site.ctor,
                    body: CoreExpr::App {
                        func: site.eval,
                        args: vars(&bindings),
                        is_tail: true,
                    },
                    bindings,
                }
            })
            .collect();
        let by_tag = CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(x)),
            alts,
            default: Some(Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(x))))),
        };
        // An immediate value has no tag to read.
        let body = CoreExpr::If {
            cond: Box::new(prim(PrimOp::ExactIsSmall, vec![CoreExpr::Var(x)])),
            then_br: Box::new(CoreExpr::Var(x)),
            else_br: Box::new(by_tag),
        };
        internal_func(
            self.b.syms.resolve(name).to_owned(),
            vec![("__et_x".to_owned(), ValType::Unknown)],
            ValType::Unknown,
            body,
        )
    }

    fn group(&mut self, bindings: Vec<CoreRecBinding>, body: CoreExpr) -> CoreExpr {
        let (thunks, others): (Vec<_>, Vec<_>) = bindings
            .into_iter()
            .partition(|b| self.sites.contains_key(&b.name));
        let names: BTreeSet<SymId> = thunks.iter().map(|b| b.name).collect();
        let cells: Vec<SymId> = thunks
            .iter()
            .map(|b| {
                let name = format!("{CELL_PREFIX}{}", self.sites[&b.name].index);
                self.b.syms.intern_owned(name)
            })
            .collect();
        // A member that mentions a thunk is made again in each evaluation. A shared one would
        // make a cycle in memory with the cells.
        let remade = dependents(&others, &names);
        let (again, once): (Vec<_>, Vec<_>) =
            others.into_iter().partition(|b| remade.contains(&b.name));
        let values = || {
            let requested = |b: &CoreRecBinding| CoreExpr::Force(Box::new(b.value.clone()));
            let again = again.iter().map(|b| b.value.clone());
            thunks.iter().map(requested).chain(again)
        };
        let all: Vec<CoreExpr> = values().collect();
        let held: Vec<CoreExpr> = values().map(|e| self.without_requests(e)).collect();
        let captures = self.captures(&free_vars(&all), &free_vars(&held), &names);
        let params: Vec<SymId> = cells
            .iter()
            .copied()
            .chain(captures.into_iter().filter(|v| !remade.contains(v)))
            .collect();
        for name in &names {
            let site = self.sites.get_mut(name).expect("a site of the group");
            site.params.clone_from(&params);
        }
        let again: Vec<CoreRecBinding> = again.into_iter().map(|b| self.member(b)).collect();
        for (thunk, &cell) in thunks.iter().zip(&cells) {
            let value = self.expr(CoreExpr::Force(Box::new(thunk.value.clone())));
            let value = self.with_members(&names, &again, value);
            let eval = self.evaluation(thunk, cell, &params, value);
            self.lifted.push(eval);
        }
        let body = self.expr(body);
        let body = self.with_members(&names, &again, body);
        let body = cells.into_iter().rev().fold(body, |body, cell| {
            let todo = self.b.todo();
            let_effect(cell, prim(PrimOp::RefNew, vec![todo]), body)
        });
        if once.is_empty() {
            return body;
        }
        CoreExpr::LetRec {
            bindings: once.into_iter().map(|b| self.member(b)).collect(),
            body: Box::new(body),
        }
    }

    fn member(&mut self, b: CoreRecBinding) -> CoreRecBinding {
        CoreRecBinding {
            value: self.expr(b.value),
            ..b
        }
    }

    /// `e` without the requests that know their thunk. They take its cells and captures, and not
    /// the thunk itself.
    fn without_requests(&self, e: CoreExpr) -> CoreExpr {
        rewrite_bottom_up(e, &mut |e| match e {
            CoreExpr::Force(thunk) => self.without_known(*thunk),
            other => other,
        })
    }

    fn without_known(&self, thunk: CoreExpr) -> CoreExpr {
        match thunk {
            CoreExpr::Var(v) if self.sites.contains_key(&v) => CoreExpr::UnitLit,
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => CoreExpr::If {
                cond,
                then_br: Box::new(self.without_known(*then_br)),
                else_br: Box::new(self.without_known(*else_br)),
            },
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => CoreExpr::Case {
                scrutinee,
                alts: alts
                    .into_iter()
                    .map(|a| CoreAlt {
                        body: self.without_known(a.body),
                        ..a
                    })
                    .collect(),
                default: default.map(|d| Box::new(self.without_known(*d))),
            },
            other => other,
        }
    }

    /// The local variables that the evaluations of a group take. The request of an outer thunk
    /// takes the cells and the captures of that thunk.
    fn captures(
        &self,
        free: &BTreeSet<SymId>,
        held: &BTreeSet<SymId>,
        names: &BTreeSet<SymId>,
    ) -> BTreeSet<SymId> {
        let outer = free
            .iter()
            .filter(|v| !names.contains(v))
            .filter_map(|v| self.sites.get(v))
            .flat_map(|site| site.params.iter().copied());
        outer
            .chain(held.iter().copied())
            .filter(|v| !names.contains(v) && !self.top.contains(v))
            .collect()
    }

    /// `e`, with the values of the thunks and the members of the group that it uses.
    fn with_members(
        &self,
        names: &BTreeSet<SymId>,
        again: &[CoreRecBinding],
        e: CoreExpr,
    ) -> CoreExpr {
        let free = free_vars([&e]);
        let e = if again.iter().any(|b| free.contains(&b.name)) {
            CoreExpr::LetRec {
                bindings: again.to_vec(),
                body: Box::new(e),
            }
        } else {
            e
        };
        let free = free_vars([&e]);
        names.intersection(&free).fold(e, |body, name| {
            let site = &self.sites[name];
            CoreExpr::Let {
                name: *name,
                value: Box::new(CoreExpr::MakeCon {
                    tag: site.tag(),
                    ctor_name: site.ctor,
                    fields: vars(&site.params),
                }),
                body: Box::new(body),
                purity: Purity::TotalPure,
            }
        })
    }

    fn evaluation(
        &mut self,
        thunk: &CoreRecBinding,
        cell: SymId,
        params: &[SymId],
        value: CoreExpr,
    ) -> CoreFunc {
        let site = &self.sites[&thunk.name];
        let (index, eval) = (site.index, site.eval);
        let b = &mut self.b;
        let [old, holders, unused, cycle] = ["__et_o_", "__et_n_", "__et_t_", "__et_cyc_"]
            .map(|prefix| b.syms.intern_owned(format!("{prefix}{index}")));
        let result = b.syms.intern_owned(format!("{VALUE_PREFIX}{index}"));

        // An ordinary thunk that requests itself gives the error and the origin of the binding.
        let request = || Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(cycle))));
        let stop = CoreExpr::LetThunk {
            name: cycle,
            cycle_mode: thunk.cycle_mode,
            value: request(),
            body: request(),
        };
        let value = if self.catches {
            let give_up = b.call("__et_drop", vec![CoreExpr::Var(cell)]);
            b.on_throw(value, give_up)
        } else {
            value
        };
        let done = b.done(CoreExpr::Var(result));
        let finish = b.seq(set(cell, done), CoreExpr::Var(result));
        let busy = b.busy(CoreExpr::IntLit(1));
        let run = b.seq(set(cell, busy), let_effect(result, value, finish));
        let alts = vec![
            b.alt("__EtDone", TAG_ET_DONE, vec![old], CoreExpr::Var(old)),
            b.alt("__EtBusy", TAG_ET_BUSY, vec![holders], stop),
            b.alt("__EtTodo", TAG_ET_TODO, vec![unused], run),
        ];
        let params = params
            .iter()
            .map(|p| (b.syms.resolve(*p).to_owned(), ValType::Unknown))
            .collect();
        internal_func(
            b.syms.resolve(eval).to_owned(),
            params,
            ValType::Unknown,
            case(get(cell), alts),
        )
    }
}

/// The members that mention one of `names`, directly or through another member.
fn dependents(members: &[CoreRecBinding], names: &BTreeSet<SymId>) -> BTreeSet<SymId> {
    let free: Vec<(SymId, BTreeSet<SymId>)> = members
        .iter()
        .map(|b| (b.name, free_vars([&b.value])))
        .collect();
    let mut found = BTreeSet::new();
    loop {
        let next: BTreeSet<SymId> = free
            .iter()
            .filter(|(_, fv)| !fv.is_disjoint(names) || !fv.is_disjoint(&found))
            .map(|(name, _)| *name)
            .collect();
        if next == found {
            return found;
        }
        found = next;
    }
}

/// `__et_hold` and `__et_drop`: one more or one fewer computation that can still finish the
/// evaluation. The cell starts again when none is left.
fn holder_functions(b: &mut Build<'_>) -> [CoreFunc; 2] {
    let [cell, n, x] = ["__et_cell", "__et_h", "__et_x"].map(|name| b.syms.intern(name));
    let one = CoreExpr::IntLit;
    let changed = |b: &mut Build<'_>, op| {
        let count = b.busy(prim(op, vec![CoreExpr::Var(n), one(1)]));
        set(cell, count)
    };
    let more = changed(b, PrimOp::Add);
    let first = b.busy(one(1));
    let fewer = changed(b, PrimOp::Sub);
    let todo = b.todo();
    let fewer = CoreExpr::If {
        cond: Box::new(prim(PrimOp::Le, vec![CoreExpr::Var(n), one(1)])),
        then_br: Box::new(set(cell, todo)),
        else_br: Box::new(fewer),
    };
    [
        ("__et_hold", more, set(cell, first)),
        ("__et_drop", fewer, CoreExpr::UnitLit),
    ]
    .map(|(name, on_busy, on_todo)| {
        let alts = vec![
            b.alt("__EtDone", TAG_ET_DONE, vec![x], CoreExpr::UnitLit),
            b.alt("__EtBusy", TAG_ET_BUSY, vec![n], on_busy),
            b.alt("__EtTodo", TAG_ET_TODO, vec![x], on_todo),
        ];
        internal_func(
            name.to_owned(),
            vec![("__et_cell".to_owned(), ValType::Unknown)],
            ValType::Unknown,
            case(get(cell), alts),
        )
    })
}

/// Whether `e` cannot perform, request, call, throw, or stop.
fn is_plain(e: &CoreExpr) -> bool {
    match e {
        CoreExpr::Prim {
            op: PrimOp::Div | PrimOp::Mod,
            ..
        } => false,
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. } => {
            infer_expr_purity(e) <= Purity::PartialPure && args.iter().all(is_plain)
        }
        CoreExpr::BuiltinCall { args, .. } => !args.is_empty() && args.iter().all(is_plain),
        CoreExpr::Let { value, body, .. } => is_plain(value) && is_plain(body),
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => is_plain(cond) && is_plain(then_br) && is_plain(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            is_plain(scrutinee)
                && alts.iter().all(|a| is_plain(&a.body))
                && default.as_deref().is_none_or(is_plain)
        }
        CoreExpr::Force(_)
        | CoreExpr::App { .. }
        | CoreExpr::CallClosure { .. }
        | CoreExpr::HostCall { .. }
        | CoreExpr::Perform { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::LetThunk { .. }
        | CoreExpr::LetRec { .. }
        | CoreExpr::Join { .. }
        | CoreExpr::Jump { .. }
        | CoreExpr::While { .. }
        | CoreExpr::Throw(_)
        | CoreExpr::TryCatch { .. }
        | CoreExpr::Resume(_) => false,
        _ => true,
    }
}

fn operands(e: &mut CoreExpr) -> Option<&mut Vec<CoreExpr>> {
    match e {
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::Perform { args, .. }
        | CoreExpr::HostCall { args, .. } => Some(args),
        _ => None,
    }
}

/// Binds the operands before the last one that is not plain. The passes that take an operand out
/// of its place leave the earlier ones behind, which changes which request comes first.
fn order_operands(expr: CoreExpr, b: &mut Build<'_>) -> CoreExpr {
    rewrite_bottom_up(expr, &mut |mut e| {
        let Some(args) = operands(&mut e) else {
            return e;
        };
        let last = args.iter().rposition(|a| !is_plain(a)).unwrap_or(0);
        let lets: Vec<(SymId, CoreExpr)> = args[..last]
            .iter_mut()
            .filter(|a| !is_plain(a))
            .map(|a| {
                let name = b.fresh("__et_p_");
                let var = variable_for_operand(a, name);
                (name, std::mem::replace(a, var))
            })
            .collect();
        lets.into_iter()
            .rev()
            .fold(e, |body, (name, value)| let_effect(name, value, body))
    })
}

/// Releases the suspended thunks of a clause at the first place from which it cannot resume.
pub(super) struct Release<'a> {
    /// The variable with the tokens of the suspended thunks.
    pub(super) busy: SymId,
    pub(super) catches: bool,
    /// The variables with a value that can resume the clause.
    pub(super) resumes: BTreeSet<SymId>,
    pub(super) b: Build<'a>,
}

impl Release<'_> {
    /// Whether `e` has a value that can resume the clause.
    fn holds(&self, e: &CoreExpr) -> bool {
        if self.resumes.is_empty() {
            return false;
        }
        let e = rewrite_bottom_up(e.clone(), &mut |mut e| {
            if is_number(&e)
                && let CoreExpr::Prim { args, .. } = &mut e
            {
                // A variable that the operation reads is a number too.
                args.retain(|a| !matches!(a, CoreExpr::Var(_)));
            }
            e
        });
        !free_vars([&e]).is_disjoint(&self.resumes)
    }

    fn can_resume(&self, e: &CoreExpr) -> bool {
        count_resumes(e) > 0 || self.holds(e)
    }

    /// Notes that `names` get parts of the value of `e`.
    fn bound(&mut self, names: impl IntoIterator<Item = SymId>, e: &CoreExpr) {
        if self.holds(e) && !is_number(e) {
            self.resumes.extend(names);
        }
    }

    pub(super) fn call(&mut self) -> CoreExpr {
        self.b.call("__et_release", vec![CoreExpr::Var(self.busy)])
    }

    /// `e`, which runs before the release. An exception from it ends the clause too.
    fn guard(&mut self, e: CoreExpr) -> CoreExpr {
        if !self.catches || is_plain(&e) {
            return e;
        }
        let release = self.call();
        self.b.on_throw(e, release)
    }

    fn after(&mut self, e: CoreExpr) -> CoreExpr {
        let result = self.b.fresh("__et_r_");
        let e = self.guard(e);
        let release = self.call();
        let rest = self.b.seq(release, CoreExpr::Var(result));
        let_effect(result, e, rest)
    }

    fn boxed(&mut self, e: CoreExpr) -> Box<CoreExpr> {
        Box::new(self.clause(e))
    }

    pub(super) fn clause(&mut self, e: CoreExpr) -> CoreExpr {
        if !self.can_resume(&e) {
            let release = self.call();
            return self.b.seq(release, e);
        }
        match e {
            // The last `resume` of a path takes the rest of the computation with it, so the
            // release is before it and the call stays a tail call.
            CoreExpr::Resume(arg) if !self.can_resume(&arg) => {
                let value = self.b.fresh("__et_rv_");
                let arg = self.guard(*arg);
                let release = self.call();
                let resume = CoreExpr::Resume(Box::new(CoreExpr::Var(value)));
                let rest = self.b.seq(release, resume);
                let_effect(value, arg, rest)
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => CoreExpr::If {
                cond: Box::new(self.guard(*cond)),
                then_br: self.boxed(*then_br),
                else_br: self.boxed(*else_br),
            },
            CoreExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                let names = alts.iter().flat_map(|a| a.bindings.iter().copied());
                self.bound(names, &scrutinee);
                CoreExpr::Case {
                    scrutinee: Box::new(self.guard(*scrutinee)),
                    alts: alts
                        .into_iter()
                        .map(|a| CoreAlt {
                            body: self.clause(a.body),
                            ..a
                        })
                        .collect(),
                    default: default.map(|d| self.boxed(*d)),
                }
            }
            CoreExpr::Let {
                name,
                value,
                body,
                purity,
            } => {
                self.bound([name], &value);
                let (value, body) = if !self.can_resume(&body) {
                    (self.boxed(*value), body)
                } else {
                    (Box::new(self.guard(*value)), self.boxed(*body))
                };
                CoreExpr::Let {
                    name,
                    value,
                    body,
                    purity,
                }
            }
            CoreExpr::LetThunk {
                name,
                cycle_mode,
                value,
                body,
            } if count_resumes(&value) == 0 => {
                self.bound([name], &value);
                CoreExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body: self.boxed(*body),
                }
            }
            CoreExpr::LetRec { bindings, body }
                if bindings.iter().all(|b| count_resumes(&b.value) == 0) =>
            {
                if bindings.iter().any(|b| self.holds(&b.value)) {
                    self.resumes.extend(bindings.iter().map(|b| b.name));
                }
                CoreExpr::LetRec {
                    bindings,
                    body: self.boxed(*body),
                }
            }
            CoreExpr::Assume { pred, body } => CoreExpr::Assume {
                pred,
                body: self.boxed(*body),
            },
            CoreExpr::TryCatch {
                body,
                catch_var,
                handler,
            } if !self.can_resume(&handler) => CoreExpr::TryCatch {
                body: self.boxed(*body),
                catch_var,
                handler: self.boxed(*handler),
            },
            // A value that can resume goes to code that is not in the clause.
            other if self.holds(&other) && !is_number(&other) => self.after(other),
            mut other => {
                let Some(args) = operands(&mut other) else {
                    return self.after(other);
                };
                let last = args.iter().rposition(|a| self.can_resume(a)).unwrap_or(0);
                for (i, a) in args[..=last].iter_mut().enumerate() {
                    let arg = take(a);
                    *a = if i == last {
                        self.clause(arg)
                    } else {
                        self.guard(arg)
                    };
                }
                other
            }
        }
    }
}

/// Whether the value of `e` is a number or a truth value, which holds no computation.
fn is_number(e: &CoreExpr) -> bool {
    matches!(e, CoreExpr::Prim { op, .. } if op.has_int_kind())
}
