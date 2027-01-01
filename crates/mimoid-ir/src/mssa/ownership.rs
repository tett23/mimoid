use super::*;
use crate::mcore::PrimOp;
use crate::sym::{RefSymTable, SymId, SymIdMap};

/// Zero-copy mapping from function names to dense [`SymId`]s and indices in `funcs`.
struct FuncIndex<'a> {
    syms: RefSymTable<'a>,
    /// Last index in `funcs` for each name (matches `BTreeMap::collect`).
    last: SymIdMap<usize>,
    /// First index in `funcs` for each name (matches `Iterator::find`).
    first: SymIdMap<usize>,
    /// Dense [`SymId`] for each function index in `funcs`.
    func_syms: Vec<SymId>,
}

impl<'a> FuncIndex<'a> {
    fn new(funcs: &'a [SsaFunc]) -> Self {
        let mut syms = RefSymTable::with_capacity(funcs.len());
        let mut last = SymIdMap::with_capacity(funcs.len());
        let mut first = SymIdMap::with_capacity(funcs.len());
        let mut func_syms = Vec::with_capacity(funcs.len());
        for (i, func) in funcs.iter().enumerate() {
            let id = syms.intern(&func.name);
            if !first.contains_key(id) {
                first.insert(id, i);
            }
            last.insert(id, i);
            func_syms.push(id);
        }
        Self {
            syms,
            last,
            first,
            func_syms,
        }
    }

    #[inline]
    fn sym_of(&self, name: &str) -> Option<SymId> {
        self.syms.get(name)
    }

    #[inline]
    fn index_of(&self, name: &str) -> Option<usize> {
        self.sym_of(name).and_then(|id| self.last.get(id).copied())
    }

    #[inline]
    fn sym_at(&self, fi: usize) -> SymId {
        self.func_syms[fi]
    }
}

/// Reusable flat adjacency list avoiding per-vreg `Vec` allocations.
struct EdgeList<T> {
    head: Vec<u32>,
    dirty: Vec<usize>,
    links: Vec<(T, u32)>,
}

impl<T: Copy> EdgeList<T> {
    fn new() -> Self {
        Self {
            head: Vec::new(),
            dirty: Vec::new(),
            links: Vec::new(),
        }
    }

    #[inline]
    fn clear(&mut self) {
        for &node in &self.dirty {
            self.head[node] = u32::MAX;
        }
        self.dirty.clear();
        self.links.clear();
    }

    #[inline]
    fn push(&mut self, from: usize, to: T) {
        if from >= self.head.len() {
            self.head.resize(from + 1, u32::MAX);
        }
        let next = self.head[from];
        if next == u32::MAX {
            self.dirty.push(from);
        }
        let link = self.links.len();
        debug_assert!(link < u32::MAX as usize);
        self.head[from] = link as u32;
        self.links.push((to, next));
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    #[inline]
    fn for_each(&self, from: usize, mut f: impl FnMut(T)) {
        let Some(&(mut cur)) = self.head.get(from) else {
            return;
        };
        while cur != u32::MAX {
            let (to, next) = self.links[cur as usize];
            f(to);
            cur = next;
        }
    }

    #[inline]
    fn first(&self, from: usize) -> Option<T> {
        let &cur = self.head.get(from)?;
        (cur != u32::MAX).then(|| self.links[cur as usize].0)
    }
}

/// Reusable scratch buffers for single-pass per-function alias, reuse, escape, and immortal
/// analysis so no `BTreeSet<VReg>` or per-vreg `Vec` is allocated per parameter or per function.
struct Scratch {
    fwd_edges: EdgeList<VReg>,
    rev_edges: EdgeList<VReg>,
    copy_fwd_edges: EdgeList<VReg>,
    pass_uses: EdgeList<(usize, usize)>,
    reused_seeds: Vec<VReg>,
    escape_seeds: Vec<VReg>,
    immortal_seeds: Vec<VReg>,
    reused: BitSet,
    escapes: BitSet,
    immortal: BitSet,
    alias_marks: Vec<u32>,
    alias_epoch: u32,
    worklist: Vec<VReg>,
    param_pos: Vec<u32>,
    has_direct_tailcall: bool,
    max_vreg: usize,
}

impl Scratch {
    fn new() -> Self {
        Self {
            fwd_edges: EdgeList::new(),
            rev_edges: EdgeList::new(),
            copy_fwd_edges: EdgeList::new(),
            pass_uses: EdgeList::new(),
            reused_seeds: Vec::new(),
            escape_seeds: Vec::new(),
            immortal_seeds: Vec::new(),
            reused: BitSet::new(),
            escapes: BitSet::new(),
            immortal: BitSet::new(),
            alias_marks: Vec::new(),
            alias_epoch: 0,
            worklist: Vec::new(),
            param_pos: Vec::new(),
            has_direct_tailcall: false,
            max_vreg: 0,
        }
    }

    fn reset_graph(&mut self, func: &SsaFunc) {
        self.fwd_edges.clear();
        self.rev_edges.clear();
        self.copy_fwd_edges.clear();
        self.pass_uses.clear();
        self.reused_seeds.clear();
        self.escape_seeds.clear();
        self.immortal_seeds.clear();
        self.has_direct_tailcall = false;
        self.max_vreg = func.num_vregs;
        for &p in &func.params {
            self.max_vreg = self.max_vreg.max(p + 1);
        }
    }

    #[inline]
    fn add_alias_edge(&mut self, src: VReg, dst: VReg, need_fwd: bool, need_rev: bool) {
        self.max_vreg = self.max_vreg.max(src + 1).max(dst + 1);
        if need_fwd {
            self.fwd_edges.push(src, dst);
        }
        if need_rev {
            self.rev_edges.push(dst, src);
        }
    }

    fn record_pass(
        &mut self,
        funcs: &FuncIndex<'_>,
        callee: &str,
        args: &[VReg],
        need_escapes: bool,
    ) -> bool {
        match funcs.index_of(callee) {
            Some(ci) => {
                if need_escapes {
                    for (ai, &a) in args.iter().enumerate() {
                        self.max_vreg = self.max_vreg.max(a + 1);
                        let pos = (ci, ai);
                        if self.pass_uses.first(a) != Some(pos) {
                            self.pass_uses.push(a, pos);
                        }
                    }
                }
                true
            }
            None => {
                if need_escapes {
                    self.escape_seeds.extend_from_slice(args);
                }
                false
            }
        }
    }

    fn populate(
        &mut self,
        func: &SsaFunc,
        funcs: &FuncIndex<'_>,
        need_reused: bool,
        need_escapes: bool,
    ) {
        self.reset_graph(func);
        let need_alias_rev = need_reused || need_escapes;
        let need_alias_fwd = need_escapes;

        for b in &func.blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::Copy { dst, src } => {
                        self.add_alias_edge(*src, *dst, need_alias_fwd, need_alias_rev);
                    }
                    SsaInst::MakeImmortal { obj } => {
                        self.max_vreg = self.max_vreg.max(*obj + 1);
                        self.immortal_seeds.push(*obj);
                    }
                    SsaInst::DropReuse { src, .. } => {
                        if need_reused {
                            self.reused_seeds.push(*src);
                        }
                        if need_escapes {
                            self.escape_seeds.push(*src);
                        }
                    }
                    SsaInst::AllocReuse {
                        token,
                        fields,
                        guaranteed_unique,
                        ..
                    } => {
                        if need_reused && *guaranteed_unique {
                            self.reused_seeds.push(*token);
                        }
                        if need_escapes {
                            self.escape_seeds.push(*token);
                            self.escape_seeds.extend_from_slice(fields);
                        }
                    }
                    SsaInst::AllocCon { fields, .. }
                    | SsaInst::MakeClosure {
                        captures: fields, ..
                    }
                    | SsaInst::MakeBounceClosure {
                        captures: fields, ..
                    }
                    | SsaInst::AllocThunk {
                        captures: fields, ..
                    } => {
                        if need_escapes {
                            self.escape_seeds.extend_from_slice(fields);
                        }
                    }
                    SsaInst::StoreField { val, .. } | SsaInst::ExcThrow { val } => {
                        if need_escapes {
                            self.escape_seeds.push(*val);
                        }
                    }
                    SsaInst::UnOp {
                        op: PrimOp::ArrayUnshare,
                        arg,
                        ..
                    } => {
                        if need_escapes {
                            self.escape_seeds.push(*arg);
                        }
                    }
                    SsaInst::Call {
                        func: callee, args, ..
                    } => {
                        self.record_pass(funcs, callee, args, need_escapes);
                    }
                    _ => {}
                }
            }
            match &b.term {
                SsaTerm::Br { target, args } => {
                    if let Some(tb) = func.blocks.get(*target) {
                        for (idx, &a) in args.iter().enumerate() {
                            if let Some(&param) = tb.params.get(idx) {
                                self.add_alias_edge(a, param, need_alias_fwd, need_alias_rev);
                            }
                        }
                    }
                }
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    for (target, args) in [(then_target, then_args), (else_target, else_args)] {
                        if let Some(tb) = func.blocks.get(*target) {
                            for (idx, &a) in args.iter().enumerate() {
                                if let Some(&param) = tb.params.get(idx) {
                                    self.add_alias_edge(a, param, need_alias_fwd, need_alias_rev);
                                }
                            }
                        }
                    }
                }
                SsaTerm::Return { val } => {
                    if need_escapes {
                        self.escape_seeds.push(*val);
                    }
                }
                SsaTerm::TailCall { func: callee, args }
                    if self.record_pass(funcs, callee, args, need_escapes) =>
                {
                    self.has_direct_tailcall = true;
                }
                _ => {}
            }
        }
    }

    fn populate_immortal(&mut self, func: &SsaFunc) {
        self.immortal.clear();
        if self.immortal_seeds.is_empty() {
            return;
        }
        self.copy_fwd_edges.clear();
        for b in &func.blocks {
            for inst in &b.insts {
                if let SsaInst::Copy { dst, src } = inst {
                    self.copy_fwd_edges.push(*src, *dst);
                }
            }
        }
        mark_reach(
            &self.copy_fwd_edges,
            &self.immortal_seeds,
            &mut self.immortal,
            &mut self.worklist,
        );
    }

    fn next_epoch(&mut self, len: usize) -> u32 {
        if self.alias_marks.len() < len {
            self.alias_marks.resize(len, 0);
        }
        if self.alias_epoch == u32::MAX {
            self.alias_marks.fill(0);
            self.alias_epoch = 1;
        } else {
            self.alias_epoch += 1;
        }
        self.alias_epoch
    }
}

fn mark_reach(edges: &EdgeList<VReg>, seeds: &[VReg], out: &mut BitSet, worklist: &mut Vec<VReg>) {
    out.clear();
    worklist.clear();
    for &seed in seeds {
        if out.insert(seed) {
            worklist.push(seed);
        }
    }
    while let Some(v) = worklist.pop() {
        edges.for_each(v, |next| {
            if out.insert(next) {
                worklist.push(next);
            }
        });
    }
}

/// unborrowing loops with a single monotonic fixpoint over typed mSSA.
/// Unified whole-program ownership and borrowing fixpoint analysis (root ADR 0146).
/// Replaces the separate `insert_shared_dups`, `propagate_owned_params`, and `TailCall`
/// inference passes.
pub fn analyze_ownership_and_borrowing(
    program: &mut SsaProgram,
) -> BTreeMap<String, OwnershipSummary> {
    let final_borrowed = compute_borrowed_params(program);
    for (fi, func) in program.funcs.iter_mut().enumerate() {
        let offset = final_borrowed.offsets[fi];
        func.borrowed_params = (0..func.params.len())
            .filter(|&pi| final_borrowed.borrowed.contains(offset + pi))
            .collect();
    }

    program
        .funcs
        .iter()
        .map(|f| {
            let borrowed_params = f.borrowed_params.clone();
            let unique_params: BTreeSet<usize> = f
                .unique_params
                .iter()
                .copied()
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            let consumed_params: BTreeSet<usize> = (0..f.params.len())
                .filter(|pi| !borrowed_params.contains(pi))
                .collect();
            (
                f.name.clone(),
                OwnershipSummary {
                    borrowed_params,
                    unique_params,
                    consumed_params,
                },
            )
        })
        .collect()
}

struct BorrowedResult {
    offsets: Vec<usize>,
    borrowed: BitSet,
}

fn compute_borrowed_params(program: &SsaProgram) -> BorrowedResult {
    let tail_calls = TailCalls::new(program);
    let given = tail_callees_given_values(program, &tail_calls);
    let num_syms = tail_calls.funcs.syms.len();
    let mut indirect_targets = BitSet::with_bits(num_syms);
    let mut thunk_abi_targets = BitSet::with_bits(num_syms);
    for func in &program.funcs {
        for b in &func.blocks {
            for inst in &b.insts {
                match inst {
                    SsaInst::MakeClosure { func: target, .. }
                    | SsaInst::MakeBounceClosure { func: target, .. } => {
                        if let Some(id) = tail_calls.funcs.sym_of(target) {
                            indirect_targets.insert(id.as_usize());
                        }
                        // The entry replaces the code of the closure, so it borrows too.
                        if let Some(entry) = program.closure_cycles.entry(target)
                            && let Some(id) = tail_calls.funcs.sym_of(entry)
                        {
                            indirect_targets.insert(id.as_usize());
                        }
                        // Its entry forwards borrowed arguments to the original (ADR 0237).
                        if let Some(origin) = program.closure_cycles.forwarded_origin(target)
                            && let Some(id) = tail_calls.funcs.sym_of(origin)
                            && !given.contains(id.as_usize())
                        {
                            indirect_targets.insert(id.as_usize());
                        }
                    }
                    SsaInst::AllocThunk { func: target, .. }
                    | SsaInst::ThunkYield {
                        cont_func: target, ..
                    } => {
                        if let Some(id) = tail_calls.funcs.sym_of(target) {
                            thunk_abi_targets.insert(id.as_usize());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Initialize borrowed positions cleanly from reuse + ABI boundary rules, and record escape
    // and tail-call constraints in a single pass per function.
    // Every rule only takes a position out of `borrowed_params`, and none stops applying when
    // others are taken out. The result is therefore the same in any order, so each rule is read
    // once and a work list follows the positions it depends on.
    let mut positions = BorrowedPositions::new(&program.funcs);
    let mut scratch = Scratch::new();

    // First pass: initialize `positions.borrowed` so `remove_after` sees exact initial state.
    for (fi, func) in program.funcs.iter().enumerate() {
        let sym_id = tail_calls.funcs.sym_at(fi).as_usize();
        let is_indirect = indirect_targets.contains(sym_id);
        let is_thunk_abi = thunk_abi_targets.contains(sym_id);
        let exported = is_exported(func);
        let is_direct_cycle = program.closure_cycles.is_direct(&func.name);

        if is_indirect {
            for pi in 0..func.params.len() {
                positions.set_borrowed(fi, pi);
            }
        } else if is_thunk_abi {
            // `__mimoid_force` borrows `cur` (param 0) and passes `forced_child` (param 1) owned (root ADR 0160).
            positions.set_borrowed(fi, 0);
        } else if is_direct_cycle {
            // A direct call on a cycle leaves nothing to release after it (ADR 0237).
        } else {
            scratch.populate(func, &tail_calls.funcs, true, false);
            if !scratch.reused_seeds.is_empty() {
                mark_reach(
                    &scratch.rev_edges,
                    &scratch.reused_seeds,
                    &mut scratch.reused,
                    &mut scratch.worklist,
                );
            } else {
                scratch.reused.clear();
            }
            for (pi, &p) in func.params.iter().enumerate() {
                if !scratch.reused.contains(p)
                    && (!exported || func.vreg_types.get(p) != Some(&ValType::Bytes))
                {
                    positions.set_borrowed(fi, pi);
                }
            }
        }
    }

    // Second pass: apply escape and tail-call transfer rules.
    for (fi, func) in program.funcs.iter().enumerate() {
        let sym_id = tail_calls.funcs.sym_at(fi).as_usize();
        let need_escapes = !indirect_targets.contains(sym_id)
            && !is_exported(func)
            && !thunk_abi_targets.contains(sym_id);
        scratch.populate(func, &tail_calls.funcs, false, need_escapes);
        if need_escapes {
            add_escapes(&mut positions, &mut scratch, fi, &func.params);
        }

        if !scratch.has_direct_tailcall {
            continue;
        }
        // Non-expanded TailCall cannot drop owned arguments in the caller after the call,
        // so the callee must accept those positions as owned (unless indirect closure target).
        scratch.populate_immortal(func);
        let param_len = func.params.len();
        if scratch.param_pos.len() < scratch.max_vreg {
            scratch.param_pos.resize(scratch.max_vreg, u32::MAX);
        }
        for (pi, &p) in func.params.iter().enumerate() {
            if scratch.param_pos[p] == u32::MAX {
                scratch.param_pos[p] = pi as u32;
            }
        }
        for bb in &func.blocks {
            let SsaTerm::TailCall { func: callee, args } = &bb.term else {
                continue;
            };
            let Some(callee_sym) = tail_calls.funcs.sym_of(callee) else {
                continue;
            };
            let Some(&ci) = tail_calls.funcs.last.get(callee_sym) else {
                continue;
            };
            if indirect_targets.contains(callee_sym.as_usize()) {
                continue;
            }
            for (idx, &a) in args.iter().enumerate() {
                let ty = func.vreg_types.get(a).copied();
                let gives = ty.is_some_and(|ty| tail_calls.give(fi, ci, ty));
                if gives && !scratch.immortal.contains(a) {
                    let target = positions.id(ci, idx);
                    let pos = scratch.param_pos.get(a).copied().unwrap_or(u32::MAX);
                    if pos != u32::MAX && (pos as usize) < param_len {
                        if let Some(tid) = target {
                            let cause = positions.id(fi, pos as usize);
                            positions.remove_after(tid, cause);
                        }
                    } else if let Some(tid) = target {
                        positions.remove_id(tid);
                    }
                }
            }
        }
        for &p in &func.params {
            scratch.param_pos[p] = u32::MAX;
        }
    }

    let offsets = positions.offsets.clone();
    let borrowed = positions.finish();
    BorrowedResult { offsets, borrowed }
}

fn is_exported(func: &SsaFunc) -> bool {
    func.is_pub && func.name != "main"
}

/// What the tail calls of a program do with the arguments that the caller owns (ADR 0146).
///
/// The borrowed parameters and the entries of closures both follow from this: a function that is
/// given a value owns it, and the code of a closure borrows its arguments, so one function cannot
/// be both.
struct TailCalls<'a> {
    funcs: FuncIndex<'a>,
    component: Vec<usize>,
    exported: Vec<bool>,
    trampolined: Vec<bool>,
}

impl<'a> TailCalls<'a> {
    fn new(program: &'a SsaProgram) -> Self {
        let funcs = FuncIndex::new(&program.funcs);
        let is_trampolined = |f| is_trampoline_candidate_func(f, &program.closure_cycles);
        let component = tail_call_components(&program.funcs, &funcs);
        Self {
            exported: program.funcs.iter().map(is_exported).collect(),
            trampolined: program.funcs.iter().map(is_trampolined).collect(),
            component,
            funcs,
        }
    }

    /// Whether `expand_non_transferring_tail_calls` may make a call, `Drop`, and `Return` of the
    /// tail call. Otherwise the caller cannot release anything after it.
    fn may_expand(&self, caller: usize, callee: usize) -> bool {
        !self.exported[callee]
            && !self.trampolined[caller]
            && !self.trampolined[callee]
            && self.component[callee] != self.component[caller]
    }

    /// Whether the callee gets the reference of an owned argument of type `ty`. A `SmallInt`
    /// never expands the call, and an exported function keeps borrowing it so that C callers see
    /// no early release.
    fn give(&self, caller: usize, callee: usize, ty: ValType) -> bool {
        is_rc_managed_type(ty)
            && if ty == ValType::SmallInt {
                !self.exported[callee]
            } else {
                !self.may_expand(caller, callee)
            }
    }
}

/// The functions (keyed by [`SymId`] index) that some tail call gives an argument to while it
/// leaves the frame of the caller.
fn tail_callees_given_values(program: &SsaProgram, tail_calls: &TailCalls<'_>) -> BitSet {
    let mut given = BitSet::with_bits(tail_calls.funcs.syms.len());
    for (caller, func) in program.funcs.iter().enumerate() {
        for bb in &func.blocks {
            let SsaTerm::TailCall { func: name, args } = &bb.term else {
                continue;
            };
            let Some(callee_sym) = tail_calls.funcs.sym_of(name) else {
                continue;
            };
            let Some(&callee) = tail_calls.funcs.last.get(callee_sym) else {
                continue;
            };
            if tail_calls.may_expand(caller, callee) {
                continue;
            }
            let is_given = |a: &VReg| {
                let ty = func.vreg_types.get(*a).copied();
                ty.is_some_and(|ty| tail_calls.give(caller, callee, ty))
            };
            if args.iter().any(is_given) {
                given.insert(callee_sym.as_usize());
            }
        }
    }
    given
}

/// Gives every function that is both the code of a closure and in `tail_callees_given_values` an
/// entry of its own for the closure.
///
/// The code of a closure borrows its arguments, and such a function has to own them. The entry
/// borrows them and calls the function.
pub(super) fn separate_closure_entries(program: &mut SsaProgram) {
    let (given_names, wrapper_sources): (BTreeSet<String>, BTreeMap<String, usize>) = {
        let tail_calls = TailCalls::new(program);
        let given = tail_callees_given_values(program, &tail_calls);
        if given.is_empty() {
            return;
        }
        let mut names = BTreeSet::new();
        let mut sources = BTreeMap::new();
        for id in given.iter() {
            let sym = SymId(id as u32);
            let name = tail_calls.funcs.syms.resolve(sym).to_owned();
            if let Some(&fi) = tail_calls.funcs.first.get(sym) {
                sources.insert(name.clone(), fi);
            }
            names.insert(name);
        }
        (names, sources)
    };
    let mut names: BTreeSet<String> = program.funcs.iter().map(|f| f.name.clone()).collect();
    let mut entries: BTreeMap<String, String> = BTreeMap::new();
    for f in &mut program.funcs {
        for inst in f.blocks.iter_mut().flat_map(|bb| &mut bb.insts) {
            if let SsaInst::MakeClosure { func, .. } | SsaInst::MakeBounceClosure { func, .. } =
                inst
                && given_names.contains(func.as_str())
            {
                let entry = entries
                    .entry(func.clone())
                    .or_insert_with(|| fresh_name(&mut names, &format!("{func}__entry")));
                func.clone_from(entry);
            }
        }
    }
    for (target, entry) in entries {
        let Some(&fi) = wrapper_sources.get(&target) else {
            continue;
        };
        let f = &program.funcs[fi];
        let types: Vec<ValType> = f
            .params
            .iter()
            .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown))
            .collect();
        let wrapper = build_closure_wrapper(entry, &target, &types, f.ret_type, f.purity);
        program.funcs.push(wrapper);
    }
}

/// The component of each function in the graph of the tail calls. The callee of a tail call
/// reaches the caller iff both are in one component.
fn tail_call_components(funcs: &[SsaFunc], index: &FuncIndex<'_>) -> Vec<usize> {
    let tail_calls: Vec<Vec<usize>> = funcs
        .iter()
        .map(|f| {
            f.blocks
                .iter()
                .filter_map(|bb| match &bb.term {
                    SsaTerm::TailCall { func, .. } => index.index_of(func),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let mut component = vec![0; funcs.len()];
    for (id, members) in tarjan_sccs(&tail_calls).into_iter().enumerate() {
        for f in members {
            component[f] = id;
        }
    }
    component
}

/// The borrowed positions of all functions, and which of them stop being borrowed with which.
struct BorrowedPositions {
    offsets: Vec<usize>,
    param_counts: Vec<usize>,
    borrowed: BitSet,
    /// The positions to take out once the index position is out.
    dependents: Vec<Vec<usize>>,
    removed: Vec<usize>,
}

impl BorrowedPositions {
    fn new(funcs: &[SsaFunc]) -> Self {
        let mut offsets = Vec::with_capacity(funcs.len());
        let mut param_counts = Vec::with_capacity(funcs.len());
        let mut total = 0usize;
        for f in funcs {
            offsets.push(total);
            param_counts.push(f.params.len());
            total += f.params.len();
        }
        Self {
            offsets,
            param_counts,
            borrowed: BitSet::with_bits(total),
            dependents: vec![Vec::new(); total],
            removed: Vec::new(),
        }
    }

    #[inline]
    fn id(&self, fi: usize, pi: usize) -> Option<usize> {
        (pi < self.param_counts[fi]).then(|| self.offsets[fi] + pi)
    }

    #[inline]
    fn set_borrowed(&mut self, fi: usize, pi: usize) {
        if let Some(pid) = self.id(fi, pi) {
            self.borrowed.insert(pid);
        }
    }

    #[inline]
    fn remove_id(&mut self, pid: usize) {
        if self.borrowed.remove(pid) {
            self.removed.push(pid);
        }
    }

    /// Takes `at` out once `cause` is not borrowed.
    #[inline]
    fn remove_after(&mut self, at: usize, cause: Option<usize>) {
        if !self.borrowed.contains(at) {
            return;
        }
        match cause {
            Some(cid) if self.borrowed.contains(cid) => {
                let deps = &mut self.dependents[cid];
                if deps.last() != Some(&at) {
                    deps.push(at);
                }
            }
            _ => self.remove_id(at),
        }
    }

    /// Follows the dependents and returns the remaining borrowed bitset.
    fn finish(mut self) -> BitSet {
        let mut next = 0;
        while let Some(&at) = self.removed.get(next) {
            next += 1;
            for dependent in std::mem::take(&mut self.dependents[at]) {
                self.remove_id(dependent);
            }
        }
        self.borrowed
    }
}

/// Takes each borrowed parameter of `fi` out when it, or an alias of it, is stored, returned,
/// reused, or passed to a position that is not borrowed.
fn add_escapes(
    positions: &mut BorrowedPositions,
    scratch: &mut Scratch,
    fi: usize,
    params: &[VReg],
) {
    if !scratch.escape_seeds.is_empty() {
        mark_reach(
            &scratch.rev_edges,
            &scratch.escape_seeds,
            &mut scratch.escapes,
            &mut scratch.worklist,
        );
    } else {
        scratch.escapes.clear();
    }
    let has_pass_uses = !scratch.pass_uses.is_empty();
    for (pi, &param) in params.iter().enumerate() {
        let Some(at) = positions.id(fi, pi) else {
            continue;
        };
        if !positions.borrowed.contains(at) {
            continue;
        }
        if scratch.escapes.contains(param) {
            positions.remove_id(at);
            continue;
        }
        if !has_pass_uses {
            continue;
        }
        let epoch = scratch.next_epoch(scratch.max_vreg);
        scratch.worklist.clear();
        scratch.alias_marks[param] = epoch;
        scratch.worklist.push(param);
        while let Some(v) = scratch.worklist.pop() {
            scratch.pass_uses.for_each(v, |(ci, ai)| {
                let cause = positions.id(ci, ai);
                positions.remove_after(at, cause);
            });
            if !positions.borrowed.contains(at) {
                break;
            }
            scratch.fwd_edges.for_each(v, |next| {
                if scratch.alias_marks[next] != epoch {
                    scratch.alias_marks[next] = epoch;
                    scratch.worklist.push(next);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(name: String, arity: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaFunc {
        SsaFunc {
            name,
            is_pub: false,
            params: (0..arity).collect(),
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts,
                term,
            }],
            num_vregs: 8,
            vreg_types: vec![ValType::HeapPtr; 8],
            ret_type: ValType::HeapPtr,
            purity: Purity::TotalPure,
        }
    }

    fn program(funcs: Vec<SsaFunc>) -> SsaProgram {
        SsaProgram {
            closure_cycles: Default::default(),
            funcs,
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
            origins: Vec::new(),
            thunk_origins: BTreeMap::new(),
            cafs: Vec::new(),
        }
    }

    /// `f0` calls `f1` and so on. The last function returns its first parameter and reads the
    /// second.
    fn chain(steps: usize, ring: bool) -> Vec<SsaFunc> {
        (0..steps)
            .map(|i| {
                let term = if i + 1 < steps || ring {
                    SsaTerm::TailCall {
                        func: format!("f{}", (i + 1) % steps),
                        args: vec![0, 1],
                    }
                } else {
                    SsaTerm::Return { val: 0 }
                };
                func(format!("f{i}"), 2, Vec::new(), term)
            })
            .collect()
    }

    fn borrowed(funcs: Vec<SsaFunc>) -> Vec<BTreeSet<usize>> {
        let mut program = program(funcs);
        let summary = analyze_ownership_and_borrowing(&mut program);
        program
            .funcs
            .iter()
            .map(|f| {
                assert_eq!(f.borrowed_params, summary[&f.name].borrowed_params);
                f.borrowed_params.clone()
            })
            .collect()
    }

    /// The result of the last function goes through the whole chain. With a pass over all
    /// functions for each step, this takes hours.
    #[test]
    fn long_tail_call_chain_is_linear() {
        const STEPS: usize = 5000;
        let only_second = vec![BTreeSet::from([1]); STEPS];
        assert_eq!(borrowed(chain(STEPS, false)), only_second);
        let mut backward = chain(STEPS, false);
        backward.reverse();
        assert_eq!(borrowed(backward), only_second);
    }

    #[test]
    fn ring_of_tail_calls_owns_what_it_is_given() {
        // Nothing owned goes in, so both parameters stay borrowed.
        let mut funcs = chain(4, true);
        assert_eq!(borrowed(funcs.clone()), vec![BTreeSet::from([0, 1]); 4]);
        // One function passes a new value as the second argument.
        funcs[2].blocks[0].insts.push(SsaInst::AllocCon {
            dst: 5,
            tag: 0,
            fields: Vec::new(),
            is_local: false,
        });
        funcs[2].blocks[0].term = SsaTerm::TailCall {
            func: "f3".to_owned(),
            args: vec![0, 5],
        };
        assert_eq!(borrowed(funcs), vec![BTreeSet::from([0]); 4]);
    }

    #[test]
    fn code_of_a_closure_in_a_ring_owns_what_it_is_given() {
        let mut funcs = chain(2, true);
        // `f1` gives `f0` a new value, and `f0` is also the code of a closure.
        funcs[1].blocks[0].insts.push(SsaInst::AllocCon {
            dst: 5,
            tag: 0,
            fields: Vec::new(),
            is_local: false,
        });
        funcs[1].blocks[0].term = SsaTerm::TailCall {
            func: "f0".to_owned(),
            args: vec![0, 5],
        };
        let make = SsaInst::MakeClosure {
            dst: 5,
            func: "f0".to_owned(),
            captures: Vec::new(),
        };
        funcs.push(func(
            "g".to_owned(),
            1,
            vec![make],
            SsaTerm::Return { val: 5 },
        ));
        let mut program = program(funcs);
        separate_closure_entries(&mut program);
        let made = &program.funcs[2].blocks[0].insts[0];
        assert!(matches!(made, SsaInst::MakeClosure { func, .. } if func == "f0__entry"));
        let summary = analyze_ownership_and_borrowing(&mut program);
        assert_eq!(summary["f0"].borrowed_params, BTreeSet::from([0]));
        assert_eq!(summary["f1"].borrowed_params, BTreeSet::from([0]));
        assert_eq!(summary["f0__entry"].borrowed_params, BTreeSet::from([0, 1]));
    }

    /// The entry takes the place of the code of the closure, so it borrows its arguments even
    /// when the function that it calls owns them (ADR 0237).
    #[test]
    fn entry_of_a_closure_on_a_cycle_borrows() {
        let make = |code: &str| SsaInst::MakeClosure {
            dst: 5,
            func: code.to_owned(),
            captures: vec![0],
        };
        let call = |callee: &str| SsaTerm::TailCall {
            func: callee.to_owned(),
            args: vec![5, 1],
        };
        let apply = SsaTerm::TailApplyClosure {
            closure: 0,
            args: vec![1],
        };
        // `f` and `g` give each other a new closure, `g` may apply what it is given, and `f` is
        // the code of the closures too.
        let test = SsaInst::LoadTag { dst: 2, src: 1 };
        let branch = SsaTerm::CondBr {
            cond: 2,
            then_target: 1,
            then_args: Vec::new(),
            else_target: 2,
            else_args: Vec::new(),
        };
        let mut g = func("g".to_owned(), 2, vec![test], branch);
        g.vreg_types[2] = ValType::Scalar;
        for (id, insts, term) in [(1, Vec::new(), apply), (2, vec![make("f")], call("f"))] {
            g.blocks.push(SsaBlock {
                id,
                params: Vec::new(),
                insts,
                term,
            });
        }
        let mut program = program(vec![
            func("f".to_owned(), 2, vec![make("f")], call("g")),
            g,
            func("start".to_owned(), 2, vec![make("f")], call("f")),
        ]);
        split_closure_cycles(&mut program, &mut vec![Default::default(); 3]);
        finish_cycle_funcs(&mut program);
        separate_closure_entries(&mut program);
        let entry = program
            .closure_cycles
            .entry("f__cycl")
            .expect("`f` is on a cycle")
            .to_owned();
        let summary = analyze_ownership_and_borrowing(&mut program);
        assert!(!summary["f"].borrowed_params.contains(&0));
        assert_eq!(summary[&entry].borrowed_params, BTreeSet::from([0, 1]));
    }
}
