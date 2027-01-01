//! Finds tail-call cycles that pass through a closure call and gives them an owning
//! calling convention (ADR 0237).
use super::*;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// The functions that `split_closure_cycles` and the passes after it added to a program (ADR 0237).
/// A function is one of them only if it is listed here, whatever its name looks like.
#[derive(Clone, Debug, Default)]
pub struct ClosureCycles {
    /// Trampolines keep their cell in one fixed place instead of the heap (ADR 0264). Set before
    /// `lower_trampolines`. The place is in use only from the return of a step until its caller
    /// has read it, and nothing else runs in between.
    pub bounce_slot: bool,
    /// The copies of each function on a cycle. The rest of the program calls the original.
    copies: BTreeMap<String, CycleCopies>,
    /// Names of the `direct` copies.
    direct: BTreeSet<String>,
    /// What closures on a cycle point at: the `closure` copies and their wrappers.
    closures: BTreeMap<String, CycleClosure>,
    /// The function that applies a closure in constant stack, for each number of arguments.
    apply_loops: BTreeMap<usize, ApplyLoop>,
}

/// The largest body, counted with the ends of its blocks, that a closure on a cycle keeps next to
/// its step (ADR 0264). A small body, such as that of `(.)`, costs less than the way through the
/// trampoline.
const MAX_COPIED_INSTS: usize = 30;

/// The bytes that the fixed place for trampoline cells needs, if the program uses it (ADR 0264).
#[must_use]
pub fn bounce_slot_bytes(program: &SsaProgram) -> Option<usize> {
    if !program.closure_cycles.bounce_slot {
        return None;
    }
    let captures = program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i {
            SsaInst::MakeBounceClosure { captures, .. } => Some(captures.len()),
            SsaInst::AllocCon {
                tag: TAG_TRAMP_DONE,
                ..
            } => Some(0),
            _ => None,
        })
        .max()?;
    Some(24 + 8 * captures)
}

#[derive(Clone, Debug)]
struct CycleCopies {
    /// The copy the cycle calls directly. It owns its parameters.
    direct: String,
    /// The copy a closure points at. It borrows its parameters.
    closure: String,
}

#[derive(Clone, Debug)]
struct CycleClosure {
    origin: String,
    /// The function the closure runs when its caller is not a trampoline.
    entry: Option<String>,
}

#[derive(Clone, Debug)]
struct ApplyLoop {
    name: String,
    trampoline: String,
}

impl ClosureCycles {
    pub(super) fn is_direct(&self, name: &str) -> bool {
        self.direct.contains(name)
    }

    /// Whether `name` is a copy or a wrapper of one, whose tail calls the trampoline runs.
    pub(super) fn contains(&self, name: &str) -> bool {
        self.is_direct(name) || self.closures.contains_key(name)
    }

    pub(super) fn is_apply_trampoline(&self, name: &str) -> bool {
        self.apply_loops.values().any(|l| l.trampoline == name)
    }

    /// Whether `name` is a function the rest of the program calls to get on a cycle. Its tail
    /// calls of closures start a trampoline when the closure is on a cycle.
    pub(super) fn is_origin(&self, name: &str) -> bool {
        self.copies.contains_key(name)
    }

    /// The original that the entry of the copy `name` forwards its borrowed arguments to. The
    /// entry of a wrapper converts them instead.
    pub(super) fn forwarded_origin(&self, name: &str) -> Option<&str> {
        let origin = &self.closures.get(name)?.origin;
        (self.copies.get(origin)?.closure == name).then_some(origin)
    }

    /// The ordinary entry of the closure code `name`, which takes its place once the steps exist.
    pub(super) fn entry(&self, name: &str) -> Option<&str> {
        self.closures.get(name)?.entry.as_deref()
    }

    /// The function a closure wrapper of `func` calls. A wrapper on a cycle hands its arguments
    /// over.
    pub(super) fn wrapper_target<'a>(&'a self, func: &'a str) -> &'a str {
        match self.closures.get(func) {
            Some(c) => &self.copies[&c.origin].direct,
            None => func,
        }
    }

    /// Records that `wrapper` wraps `func`.
    pub(super) fn add_wrapper(&mut self, func: &str, wrapper: &str) {
        if let Some(c) = self.closures.get(func).cloned() {
            self.closures.insert(wrapper.to_owned(), c);
        }
    }

    pub(super) fn apply_loop(&self, arity: usize) -> &str {
        &self.apply_loops[&arity].name
    }

    /// Names of the functions that apply closures, with their numbers of arguments.
    pub(super) fn apply_loops(&self) -> impl Iterator<Item = (usize, &str)> {
        self.apply_loops.iter().map(|(&n, l)| (n, l.name.as_str()))
    }
}

/// Makes `base` a name that no function has, and takes it.
pub(super) fn fresh_name(names: &mut BTreeSet<String>, base: &str) -> String {
    let free = |n: &str| !names.contains(n) && !names.contains(&step_name(n));
    let name = std::iter::once(base.to_owned())
        .chain((1usize..).map(|i| format!("{base}_{i}")))
        .find(|n| free(n))
        .unwrap_or_default();
    names.insert(name.clone());
    name
}

fn func_names(program: &SsaProgram) -> BTreeSet<String> {
    program.funcs.iter().map(|f| f.name.clone()).collect()
}

type Node = usize;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Token {
    /// A closure of a function with this many arguments supplied.
    Fn(usize, usize),
    Con(u32),
    /// The thunk that a thunk function computes, as it sees itself. Elsewhere a thunk is the value
    /// it computes.
    Thunk(usize),
    /// Anything that left the analysed code.
    Escaped,
}

#[derive(Clone, Copy)]
enum Use {
    Load(usize, Node),
    Force(Node),
    /// A closure call of `Program::calls`, with its arguments from this position on.
    Apply(usize, usize),
}

/// A call of a closure.
struct ClosureCall {
    args: Vec<Node>,
    dst: Node,
    /// The function that makes the call in tail position.
    tail_of: Option<usize>,
}

const ESC: Node = 0;

/// Hashes the small keys of the analysis.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }

    fn write_isize(&mut self, n: isize) {
        self.write_u64(n as u64);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type KeyMap<K, V> = HashMap<K, V, BuildHasherDefault<KeyHasher>>;

/// More tokens than this are looked up in a bit set instead of the list.
const FEW_TOKENS: usize = 16;

/// A place that more values than this reach counts as unknown. Such places are where most of the
/// values of a large program come together, and following each value there costs far more than
/// the rest of the compilation.
const MAX_TOKENS: usize = 64;

/// The values that reach one register, field or result.
#[derive(Default)]
struct NodeState {
    /// Whether the node can hold a pointer.
    boxed: bool,
    /// Tokens before this position in `tokens` have been passed on.
    done: usize,
    tokens: Vec<u32>,
    members: BitSet,
    succ: Vec<u32>,
    uses: Vec<Use>,
}

#[derive(Default)]
struct Flow {
    tokens: Vec<Token>,
    token_ids: KeyMap<Token, u32>,
    nodes: Vec<NodeState>,
    fields: KeyMap<(u32, usize), Node>,
    work: Vec<Node>,
    /// The node that holds the values of a node, which is the node itself for most.
    merged: Vec<Node>,
}

impl Flow {
    fn node(&mut self, boxed: bool) -> Node {
        self.nodes.push(NodeState {
            boxed,
            done: 0,
            tokens: Vec::new(),
            members: BitSet::new(),
            succ: Vec::new(),
            uses: Vec::new(),
        });
        self.merged.push(self.merged.len());
        self.nodes.len() - 1
    }

    fn find(&self, mut n: Node) -> Node {
        while self.merged[n] != n {
            n = self.merged[n];
        }
        n
    }

    /// Makes `n`, which nothing has used yet, the same node as `source`, its only source.
    fn alias(&mut self, n: Node, source: Node) {
        if !self.nodes[n].boxed {
            return;
        }
        let source = self.find(source);
        if self.nodes[source].boxed {
            self.merged[n] = source;
        } else {
            self.nodes[n].boxed = false;
        }
    }

    fn holds(&self, n: Node, id: u32) -> bool {
        let node = &self.nodes[n];
        if node.tokens.len() <= FEW_TOKENS {
            node.tokens.contains(&id)
        } else {
            node.members.contains(id as usize)
        }
    }

    fn add_id(&mut self, n: Node, id: u32) {
        let n = self.find(n);
        if !self.nodes[n].boxed || self.holds(n, id) {
            return;
        }
        let node = &mut self.nodes[n];
        if node.done == node.tokens.len() {
            self.work.push(n);
        }
        node.tokens.push(id);
        let first_in_set = match node.tokens.len() {
            len if len <= FEW_TOKENS => return,
            len if len == FEW_TOKENS + 1 => 0,
            len => len - 1,
        };
        for &t in &node.tokens[first_in_set..] {
            node.members.ensure_bits(t as usize + 1);
            node.members.insert(t as usize);
        }
    }

    fn add(&mut self, n: Node, t: Token) {
        let next = self.tokens.len() as u32;
        let id = *self.token_ids.entry(t).or_insert(next);
        if id == next {
            self.tokens.push(t);
        }
        self.add_id(n, id);
    }

    /// Everything that reaches `from` also reaches `to`. The values that have reached it so far
    /// are passed on here, and later ones when they arrive.
    fn edge(&mut self, from: Node, to: Node) {
        let (from, to) = (self.find(from), self.find(to));
        if from == to || !self.nodes[from].boxed || !self.nodes[to].boxed {
            return;
        }
        if from == ESC {
            self.add(to, Token::Escaped);
            return;
        }
        if self.nodes[from].succ.last() == Some(&(to as u32)) {
            return;
        }
        self.nodes[from].succ.push(to as u32);
        for i in 0..self.nodes[from].done {
            self.add_id(to, self.nodes[from].tokens[i]);
        }
    }

    fn field(&mut self, tag: u32, index: usize) -> Node {
        if let Some(&n) = self.fields.get(&(tag, index)) {
            return n;
        }
        let n = self.node(true);
        self.fields.insert((tag, index), n);
        if let Some(&id) = self.token_ids.get(&Token::Con(tag))
            && self.holds(ESC, id)
        {
            self.edge(n, ESC);
        }
        n
    }
}

struct Program<'a> {
    funcs: &'a [SsaFunc],
    base: Vec<Node>,
    ret: Vec<Node>,
    captures: KeyMap<(usize, usize), Node>,
    /// Tail calls: caller, callee, whether the call goes through a closure.
    tail: BTreeSet<(usize, usize, bool)>,
    calls: Vec<ClosureCall>,
    /// Closure calls attached to the result of another closure call.
    chained: BTreeSet<(Node, usize, usize)>,
}

impl Program<'_> {
    fn param(&self, f: usize, i: usize) -> Option<Node> {
        self.funcs[f].params.get(i).map(|&v| self.base[f] + v)
    }

    fn attach(&mut self, flow: &mut Flow, n: Node, u: Use) {
        let n = flow.find(n);
        if n == ESC {
            self.apply_use(flow, Token::Escaped, u);
            return;
        }
        for i in 0..flow.nodes[n].done {
            let t = flow.tokens[flow.nodes[n].tokens[i] as usize];
            self.apply_use(flow, t, u);
        }
        flow.nodes[n].uses.push(u);
    }

    fn attach_call(&mut self, flow: &mut Flow, closure: Node, call: ClosureCall) {
        self.calls.push(call);
        self.attach(flow, closure, Use::Apply(self.calls.len() - 1, 0));
    }

    /// Attaches the rest of a closure call to the result it applies to.
    fn chain(&mut self, flow: &mut Flow, n: Node, call: usize, from: usize) {
        if self.chained.insert((flow.find(n), call, from)) {
            self.attach(flow, n, Use::Apply(call, from));
        }
    }

    fn apply_use(&mut self, flow: &mut Flow, t: Token, u: Use) {
        match (u, t) {
            (Use::Load(i, dst), Token::Con(tag)) => {
                let n = flow.field(tag, i);
                flow.edge(n, dst);
            }
            (Use::Load(i, dst), Token::Thunk(f)) => {
                if let Some(&n) = i.checked_sub(1).and_then(|k| self.captures.get(&(f, k))) {
                    flow.edge(n, dst);
                }
            }
            (Use::Load(_, dst), Token::Escaped) => flow.edge(ESC, dst),
            (Use::Force(dst), Token::Thunk(f)) => flow.edge(self.ret[f], dst),
            (Use::Force(dst), t) => flow.add(dst, t),
            (Use::Apply(c, from), Token::Thunk(f)) => self.chain(flow, self.ret[f], c, from),
            (Use::Apply(c, from), Token::Escaped) => {
                let call = &self.calls[c];
                for &a in &call.args[from..] {
                    flow.edge(a, ESC);
                }
                flow.edge(ESC, call.dst);
                if let Some(caller) = call.tail_of {
                    self.tail.insert((caller, self.funcs.len(), true));
                }
            }
            (Use::Apply(c, from), Token::Fn(f, have)) => {
                let call = &self.calls[c];
                let given = call.args.len() - from;
                let need = self.funcs[f].params.len().saturating_sub(have);
                for (i, &a) in call.args[from..].iter().take(need).enumerate() {
                    if let Some(p) = self.param(f, have + i) {
                        flow.edge(a, p);
                    }
                }
                if given < need {
                    flow.add(call.dst, Token::Fn(f, have + given));
                } else if given == need {
                    flow.edge(self.ret[f], call.dst);
                    if let Some(caller) = call.tail_of {
                        self.tail.insert((caller, f, true));
                    }
                } else {
                    self.chain(flow, self.ret[f], c, from + need);
                }
            }
            _ => {}
        }
    }

    fn escape(&self, flow: &mut Flow, t: Token) {
        match t {
            Token::Fn(f, have) => {
                for i in have..self.funcs[f].params.len() {
                    if let Some(p) = self.param(f, i) {
                        flow.edge(ESC, p);
                    }
                }
                flow.edge(self.ret[f], ESC);
            }
            Token::Con(tag) => {
                let fields: Vec<Node> = flow
                    .fields
                    .iter()
                    .filter(|((t, _), _)| *t == tag)
                    .map(|(_, &n)| n)
                    .collect();
                for n in fields {
                    flow.edge(n, ESC);
                }
            }
            Token::Thunk(f) => flow.edge(self.ret[f], ESC),
            Token::Escaped => {}
        }
    }

    fn solve(&mut self, flow: &mut Flow) {
        while let Some(n) = flow.work.pop() {
            let n = flow.find(n);
            while let Some(&id) = flow.nodes[n].tokens.get(flow.nodes[n].done) {
                if n != ESC && flow.nodes[n].tokens.len() > MAX_TOKENS {
                    self.give_up(flow, n);
                    break;
                }
                flow.nodes[n].done += 1;
                let t = flow.tokens[id as usize];
                if n == ESC {
                    self.escape(flow, t);
                }
                for i in 0..flow.nodes[n].uses.len() {
                    let u = flow.nodes[n].uses[i];
                    self.apply_use(flow, t, u);
                }
                for i in 0..flow.nodes[n].succ.len() {
                    let to = flow.nodes[n].succ[i] as Node;
                    flow.add_id(to, id);
                }
            }
        }
    }

    /// Counts the values of `n` as unknown.
    fn give_up(&mut self, flow: &mut Flow, n: Node) {
        flow.merged[n] = ESC;
        let node = std::mem::take(&mut flow.nodes[n]);
        for id in node.tokens {
            flow.add_id(ESC, id);
        }
        for to in node.succ {
            flow.edge(ESC, to as Node);
        }
        for u in node.uses {
            self.apply_use(flow, Token::Escaped, u);
        }
    }
}

/// Tail calls of the program with the closures that reach each closure call.
fn tail_edges(program: &SsaProgram) -> BTreeSet<(usize, usize, bool)> {
    let mut names = SymTable::with_capacity(program.funcs.len());
    for f in &program.funcs {
        names.intern(&f.name);
    }
    let find = |name: &str| names.get(name).map(|id| id.as_usize());
    let mut flow = Flow::default();
    flow.node(true);
    flow.add(ESC, Token::Escaped);
    let thrown = flow.node(true);
    let mut p = Program {
        funcs: &program.funcs,
        base: Vec::new(),
        ret: Vec::new(),
        captures: KeyMap::default(),
        tail: BTreeSet::new(),
        calls: Vec::new(),
        chained: BTreeSet::new(),
    };
    for f in &program.funcs {
        p.base.push(flow.nodes.len());
        for v in 0..f.num_vregs {
            let boxed = matches!(
                f.vreg_types.get(v),
                None | Some(ValType::Unknown | ValType::HeapPtr)
            );
            flow.node(boxed);
        }
        let r = flow.node(!is_raw_val_type(f.ret_type));
        p.ret.push(r);
    }
    for (i, f) in program.funcs.iter().enumerate() {
        for inst in f.blocks.iter().flat_map(|bb| &bb.insts) {
            let (dst, source) = match inst {
                SsaInst::Copy { dst, src } => (*dst, Some(p.base[i] + src)),
                SsaInst::Call { dst, func, .. } | SsaInst::AllocThunk { dst, func, .. } => {
                    (*dst, find(func).map(|t| p.ret[t]))
                }
                SsaInst::CafRef { dst, caf } => {
                    (*dst, find(&caf_entry_name(caf)).map(|t| p.ret[t]))
                }
                _ => continue,
            };
            if let Some(source) = source {
                flow.alias(p.base[i] + dst, source);
            }
        }
    }
    for (i, f) in program.funcs.iter().enumerate() {
        let at = p.base[i];
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::MakeClosure {
                        dst,
                        func,
                        captures,
                    } => match find(func) {
                        Some(t) => {
                            for (k, &c) in captures.iter().enumerate() {
                                if let Some(q) = p.param(t, k) {
                                    flow.edge(at + c, q);
                                }
                            }
                            flow.add(at + dst, Token::Fn(t, captures.len()));
                        }
                        None => flow.add(at + dst, Token::Escaped),
                    },
                    SsaInst::Copy { .. } => {}
                    SsaInst::Select {
                        dst,
                        then_val,
                        else_val,
                        ..
                    } => {
                        flow.edge(at + then_val, at + dst);
                        flow.edge(at + else_val, at + dst);
                    }
                    SsaInst::AllocCon {
                        dst, tag, fields, ..
                    }
                    | SsaInst::AllocReuse {
                        dst, tag, fields, ..
                    } => {
                        for (k, &v) in fields.iter().enumerate() {
                            let n = flow.field(*tag, k);
                            flow.edge(at + v, n);
                        }
                        flow.add(at + dst, Token::Con(*tag));
                    }
                    SsaInst::LoadField { dst, src, index } => {
                        p.attach(&mut flow, at + src, Use::Load(*index, at + dst));
                    }
                    SsaInst::AllocThunk { func, captures, .. } => {
                        let Some(t) = find(func) else {
                            continue;
                        };
                        for (k, &c) in captures.iter().enumerate() {
                            let n = *p.captures.entry((t, k)).or_insert_with(|| flow.node(true));
                            flow.edge(at + c, n);
                        }
                        if let Some(q) = p.param(t, 0) {
                            flow.add(q, Token::Thunk(t));
                        }
                    }
                    SsaInst::CafRef { dst, caf } => {
                        if find(&caf_entry_name(caf)).is_none() {
                            flow.add(at + dst, Token::Escaped);
                        }
                    }
                    SsaInst::Force { dst, src } => {
                        p.attach(&mut flow, at + src, Use::Force(at + dst));
                    }
                    SsaInst::ThunkYield {
                        dst,
                        thunk_self,
                        child,
                        cont_func,
                    } => {
                        if let Some(t) = find(cont_func) {
                            if let Some(q) = p.param(t, 0) {
                                flow.edge(at + thunk_self, q);
                            }
                            if let Some(q) = p.param(t, 1) {
                                p.attach(&mut flow, at + child, Use::Force(q));
                            }
                            flow.edge(p.ret[t], at + dst);
                        }
                    }
                    SsaInst::Call { func, args, .. } => {
                        if let Some(t) = find(func) {
                            for (k, &a) in args.iter().enumerate() {
                                if let Some(q) = p.param(t, k) {
                                    flow.edge(at + a, q);
                                }
                            }
                        }
                    }
                    SsaInst::ApplyClosure { dst, closure, args } => {
                        let args = args.iter().map(|a| at + a).collect();
                        let dst = at + dst;
                        let call = ClosureCall {
                            args,
                            dst,
                            tail_of: None,
                        };
                        p.attach_call(&mut flow, at + closure, call);
                    }
                    SsaInst::ExcThrow { val } => flow.edge(at + val, thrown),
                    SsaInst::ExcTake { dst } => flow.edge(thrown, at + dst),
                    // The host, like a caller of an exported function, keeps its own frame below
                    // the closures it calls, so nothing it does is on a tail-call cycle.
                    SsaInst::HostCall { .. }
                    | SsaInst::Dup { .. }
                    | SsaInst::Drop { .. }
                    | SsaInst::DropReuse { .. }
                    | SsaInst::LoadTag { .. }
                    | SsaInst::MakeImmortal { .. }
                    | SsaInst::MakeCyclic { .. }
                    | SsaInst::ConstInt { .. }
                    | SsaInst::ConstBool { .. }
                    | SsaInst::ConstStr { .. }
                    | SsaInst::ConstFloat { .. }
                    | SsaInst::ConstTaggedInt { .. }
                    | SsaInst::BigIntLit { .. }
                    | SsaInst::BinOp { .. }
                    | SsaInst::UnOp { .. }
                    | SsaInst::BoxInt { .. }
                    | SsaInst::BoxF64 { .. }
                    | SsaInst::UnboxInt { .. }
                    | SsaInst::UnboxF64 { .. }
                    | SsaInst::DecodeBits { .. }
                    | SsaInst::TagImm63 { .. }
                    | SsaInst::UntagImm63 { .. }
                    | SsaInst::ExcCheck { .. }
                    | SsaInst::Safepoint => {}
                    other => {
                        for_each_inst_input(other, |v| flow.edge(at + v, ESC));
                        if let Some(d) = inst_dst(other) {
                            flow.add(at + d, Token::Escaped);
                        }
                    }
                }
            }
            let mut branch = |target: BlockId, args: &[VReg]| {
                if let Some(b) = f.blocks.iter().find(|b| b.id == target) {
                    for (&a, &q) in args.iter().zip(&b.params) {
                        flow.edge(at + a, at + q);
                    }
                }
            };
            match &bb.term {
                SsaTerm::Return { val } => flow.edge(at + val, p.ret[i]),
                SsaTerm::Br { target, args } => branch(*target, args),
                SsaTerm::CondBr {
                    then_target,
                    then_args,
                    else_target,
                    else_args,
                    ..
                } => {
                    branch(*then_target, then_args);
                    branch(*else_target, else_args);
                }
                SsaTerm::TailCall { func, args } => {
                    if let Some(t) = find(func) {
                        for (k, &a) in args.iter().enumerate() {
                            if let Some(q) = p.param(t, k) {
                                flow.edge(at + a, q);
                            }
                        }
                        flow.edge(p.ret[t], p.ret[i]);
                        p.tail.insert((i, t, false));
                    }
                }
                SsaTerm::TailApplyClosure { closure, args } => {
                    let args = args.iter().map(|a| at + a).collect();
                    let dst = p.ret[i];
                    let call = ClosureCall {
                        args,
                        dst,
                        tail_of: Some(i),
                    };
                    p.attach_call(&mut flow, at + closure, call);
                }
                SsaTerm::Trap | SsaTerm::RuntimeFail { .. } => {}
            }
        }
    }
    p.solve(&mut flow);
    // All closures that escape share one point of the graph.
    for &id in &flow.nodes[ESC].tokens {
        if let Token::Fn(t, _) = flow.tokens[id as usize] {
            p.tail.insert((program.funcs.len(), t, true));
        }
    }
    p.tail
}

/// Whether reference counting turns a tail call of `func` on a cycle into an ordinary call,
/// because something has to be released after it. `on_cycle` tells which direct callees count.
fn opens_tail_call(
    func: &SsaFunc,
    params_of: &BTreeMap<&str, Vec<ValType>>,
    tail_apply_fns: &BTreeSet<String>,
    on_cycle: impl Fn(&str) -> bool,
    applies_on_cycle: bool,
) -> bool {
    let ty = |v: VReg| func.vreg_types.get(v).copied().unwrap_or(ValType::Unknown);
    // A raw value passed as a uniform one is boxed first, and the box has to be released.
    let made_here = |v: VReg| is_raw_val_type(ty(v)) || !func.params.contains(&v);
    func.blocks.iter().any(|bb| match &bb.term {
        SsaTerm::TailCall { func: callee, args } if on_cycle(callee) => {
            let params = params_of.get(callee.as_str());
            args.iter().enumerate().any(|(i, &a)| {
                let raw_param = params
                    .and_then(|p| p.get(i))
                    .is_some_and(|&t| is_raw_val_type(t));
                !raw_param
                    && ty(a) != ValType::SmallInt
                    && made_here(a)
                    && !is_empty_capture_tail_closure_vreg(func, a, tail_apply_fns)
            })
        }
        SsaTerm::TailApplyClosure { closure, args } if applies_on_cycle => {
            !is_empty_capture_tail_closure_loop(
                func,
                *closure,
                args,
                &func.vreg_types,
                tail_apply_fns,
            ) && (args.len() >= 2 || made_here(*closure) || args.iter().any(|&a| made_here(a)))
        }
        _ => false,
    })
}

/// Copies the functions on each cycle through a closure call, so that the cycle passes ownership
/// and returns uniform values while the rest of the program keeps calling the original.
pub(super) fn split_closure_cycles(
    program: &mut SsaProgram,
    ctor_layouts: &mut Vec<CtorFieldLayoutMap>,
) {
    let tail_apply_fns: BTreeSet<String> = program
        .funcs
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .any(|bb| matches!(bb.term, SsaTerm::TailApplyClosure { .. }))
        })
        .map(|f| f.name.clone())
        .collect();
    if tail_apply_fns.is_empty() {
        return;
    }
    let edges = tail_edges(program);
    let mut adj = vec![Vec::new(); program.funcs.len() + 1];
    for &(from, to, _) in &edges {
        adj[from].push(to);
    }
    let mut comp = vec![usize::MAX; program.funcs.len() + 1];
    for (c, scc) in crate::sym::tarjan_sccs(&adj).into_iter().enumerate() {
        for f in scc {
            comp[f] = c;
        }
    }
    let applies: BTreeSet<usize> = edges
        .iter()
        .filter(|(from, to, closure)| *closure && comp[*from] == comp[*to])
        .map(|(from, ..)| *from)
        .collect();
    let through_closure: BTreeSet<usize> = applies.iter().map(|&f| comp[f]).collect();
    if through_closure.is_empty() {
        return;
    }
    let comp_of: BTreeMap<&str, usize> = program
        .funcs
        .iter()
        .enumerate()
        .filter(|(i, _)| through_closure.contains(&comp[*i]))
        .map(|(i, f)| (f.name.as_str(), comp[i]))
        .collect();
    let params_of: BTreeMap<&str, Vec<ValType>> = program
        .funcs
        .iter()
        .filter(|f| comp_of.contains_key(f.name.as_str()))
        .map(|f| {
            let types = f
                .params
                .iter()
                .map(|&p| f.vreg_types.get(p).copied().unwrap_or(ValType::Unknown));
            (f.name.as_str(), types.collect())
        })
        .collect();
    let opened: BTreeSet<usize> = program
        .funcs
        .iter()
        .enumerate()
        .filter(|(i, f)| {
            let c = comp[*i];
            through_closure.contains(&c)
                && opens_tail_call(
                    f,
                    &params_of,
                    &tail_apply_fns,
                    |callee| comp_of.get(callee) == Some(&c),
                    applies.contains(i),
                )
        })
        .map(|(i, _)| comp[i])
        .collect();
    let group: BTreeMap<String, usize> = program
        .funcs
        .iter()
        .enumerate()
        .filter(|(i, f)| {
            opened.contains(&comp[*i]) && !is_trampoline_candidate_func(f, &program.closure_cycles)
        })
        .map(|(i, f)| (f.name.clone(), comp[i]))
        .collect();
    let mut names = func_names(program);
    let mut cycles = ClosureCycles::default();
    for origin in group.keys() {
        let direct = fresh_name(&mut names, &format!("{origin}__cyc"));
        let closure = fresh_name(&mut names, &format!("{origin}__cycl"));
        cycles.direct.insert(direct.clone());
        cycles.closures.insert(
            closure.clone(),
            CycleClosure {
                origin: origin.clone(),
                entry: None,
            },
        );
        cycles
            .copies
            .insert(origin.clone(), CycleCopies { direct, closure });
    }
    for i in 0..program.funcs.len() {
        let Some(&own) = group.get(&program.funcs[i].name) else {
            continue;
        };
        let copies = &cycles.copies[&program.funcs[i].name];
        for name in [&copies.direct, &copies.closure] {
            let mut c = program.funcs[i].clone();
            c.name.clone_from(name);
            c.is_pub = false;
            c.ret_type = ValType::Unknown;
            for bb in &mut c.blocks {
                if let SsaTerm::TailCall { func, .. } = &mut bb.term
                    && group.get(func.as_str()) == Some(&own)
                {
                    func.clone_from(&cycles.copies[func.as_str()].direct);
                }
            }
            program.funcs.push(c);
            ctor_layouts.push(ctor_layouts[i].clone());
        }
    }
    for f in &mut program.funcs {
        for inst in f.blocks.iter_mut().flat_map(|bb| &mut bb.insts) {
            if let SsaInst::MakeClosure { func, .. } = inst
                && let Some(copies) = cycles.copies.get(func.as_str())
            {
                func.clone_from(&copies.closure);
            }
        }
    }
    program.closure_cycles = cycles;
}

/// Drops the private functions chosen by `droppable` that nothing refers to. A closure on a cycle
/// also refers to its original while its entry, which calls the original, is not there yet.
fn drop_unreferenced(program: &mut SsaProgram, droppable: impl Fn(&SsaFunc) -> bool) {
    loop {
        let mut unused: BTreeSet<&str> = program
            .funcs
            .iter()
            .filter(|f| !f.is_pub && f.name != "main" && droppable(f))
            .map(|f| f.name.as_str())
            .collect();
        for f in &program.funcs {
            if let Some(step) = &f.step_func {
                unused.remove(step.as_str());
            }
            for bb in &f.blocks {
                for inst in &bb.insts {
                    if let SsaInst::Call { func, .. }
                    | SsaInst::MakeClosure { func, .. }
                    | SsaInst::MakeBounceClosure { func, .. }
                    | SsaInst::AllocThunk { func, .. }
                    | SsaInst::ThunkYield {
                        cont_func: func, ..
                    } = inst
                    {
                        unused.remove(func.as_str());
                        if let Some(c) = program.closure_cycles.closures.get(func)
                            && c.entry.is_none()
                        {
                            unused.remove(c.origin.as_str());
                        }
                    }
                }
                if let SsaTerm::TailCall { func, .. } = &bb.term {
                    unused.remove(func.as_str());
                }
            }
        }
        if unused.is_empty() {
            return;
        }
        let unused: BTreeSet<String> = unused.into_iter().map(str::to_owned).collect();
        program.funcs.retain(|f| !unused.contains(&f.name));
    }
}

/// Drops the copies and the originals that nothing refers to, and adds the ordinary entries of
/// the closures on cycles.
pub(super) fn finish_cycle_funcs(program: &mut SsaProgram) {
    if program.closure_cycles.copies.is_empty() {
        return;
    }
    let mut cycles = std::mem::take(&mut program.closure_cycles);
    program.closure_cycles.closures.clone_from(&cycles.closures);
    drop_unreferenced(program, |f| {
        cycles.contains(&f.name) || cycles.is_origin(&f.name)
    });
    let mut names = func_names(program);
    cycles.direct.retain(|n| names.contains(n));
    cycles.closures.retain(|n, _| names.contains(n));
    let used: BTreeSet<&str> = cycles
        .closures
        .values()
        .map(|c| c.origin.as_str())
        .collect();
    cycles
        .copies
        .retain(|origin, c| cycles.direct.contains(&c.direct) || used.contains(origin.as_str()));
    for (name, c) in &mut cycles.closures {
        let Some(target) = program.funcs.iter().find(|f| f.name == c.origin) else {
            continue;
        };
        let types: Vec<ValType> = target
            .params
            .iter()
            .map(|&p| {
                let ty = target.vreg_types.get(p).copied();
                ty.unwrap_or(ValType::Unknown)
            })
            .collect();
        let entry = fresh_name(&mut names, &format!("{name}_entry"));
        let wrapper = build_closure_wrapper(
            entry.clone(),
            &c.origin,
            &types,
            target.ret_type,
            target.purity,
        );
        program.funcs.push(wrapper);
        c.entry = Some(entry);
    }
    program.closure_cycles = cycles;
}

/// Names the functions that apply the closures which the originals tail-call.
pub(super) fn plan_apply_loops(program: &mut SsaProgram) {
    if program.closure_cycles.copies.is_empty() {
        return;
    }
    let mut names = func_names(program);
    let arities: BTreeSet<usize> = program
        .funcs
        .iter()
        .filter(|f| program.closure_cycles.is_origin(&f.name))
        .flat_map(|f| &f.blocks)
        .filter_map(|bb| match &bb.term {
            SsaTerm::TailApplyClosure { args, .. } => Some(args.len()),
            _ => None,
        })
        .collect();
    for arity in arities {
        let name = fresh_name(&mut names, &format!("__tramp_loop_{arity}"));
        let trampoline = fresh_name(&mut names, &format!("__tramp_loop_step_{arity}"));
        program
            .closure_cycles
            .apply_loops
            .insert(arity, ApplyLoop { name, trampoline });
    }
}

/// Adds the functions named by `plan_apply_loops`.
pub(super) fn add_apply_loops(program: &mut SsaProgram) {
    for (&arity, names) in &program.closure_cycles.apply_loops {
        program.funcs.extend(build_apply_loop(arity, names));
    }
}

/// Builds the function that applies a closure in a trampoline if the closure can take part in
/// one, and directly otherwise. It borrows every argument.
fn build_apply_loop(arity: usize, names: &ApplyLoop) -> [SsaFunc; 2] {
    let params: Vec<VReg> = (0..=arity).collect();
    let args: Vec<VReg> = (1..=arity).collect();
    let func = |name: String, blocks: Vec<SsaBlock>, raw: &[VReg], num_vregs: usize| {
        let mut vreg_types = vec![ValType::Unknown; num_vregs];
        vreg_types[0] = ValType::HeapPtr;
        for &v in raw {
            vreg_types[v] = ValType::Scalar;
        }
        SsaFunc {
            name,
            is_pub: false,
            params: params.clone(),
            borrowed_params: (0..=arity).collect(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks,
            num_vregs,
            vreg_types,
            ret_type: ValType::Unknown,
            purity: Purity::PartialPure,
        }
    };
    let block = |id: BlockId, insts: Vec<SsaInst>, term: SsaTerm| SsaBlock {
        id,
        params: Vec::new(),
        insts,
        term,
    };
    let n = arity + 1;
    let (flags, none, steps, looped, direct) = (n, n + 1, n + 2, n + 3, n + 4);
    let choose = block(
        0,
        vec![
            SsaInst::ClosureFlags {
                dst: flags,
                closure: 0,
            },
            SsaInst::ConstInt { dst: none, val: -1 },
            SsaInst::BinOp {
                dst: steps,
                op: PrimOp::Gt,
                kind: IntKind::Unresolved,
                lhs: flags,
                rhs: none,
            },
        ],
        SsaTerm::CondBr {
            cond: steps,
            then_target: 1,
            then_args: Vec::new(),
            else_target: 2,
            else_args: Vec::new(),
        },
    );
    let trampolined = block(
        1,
        vec![SsaInst::Call {
            dst: looped,
            func: names.trampoline.clone(),
            args: params.clone(),
        }],
        SsaTerm::Return { val: looped },
    );
    let plain = block(
        2,
        vec![SsaInst::ApplyClosure {
            dst: direct,
            closure: 0,
            args: args.clone(),
        }],
        SsaTerm::Return { val: direct },
    );
    let start = block(
        0,
        Vec::new(),
        SsaTerm::TailApplyClosure { closure: 0, args },
    );
    [
        func(
            names.name.clone(),
            vec![choose, trampolined, plain],
            &[flags, none, steps],
            n + 5,
        ),
        func(names.trampoline.clone(), vec![start], &[], n),
    ]
}

/// Once the steps exist, a closure on a cycle keeps its step and runs its ordinary entry
/// otherwise. A function only the cycle calls directly is nothing but its step.
pub(super) fn use_cycle_entries(program: &mut SsaProgram) {
    if program.closure_cycles.copies.is_empty() {
        return;
    }
    let cycles = std::mem::take(&mut program.closure_cycles);
    program.closure_cycles.bounce_slot = cycles.bounce_slot;
    let names: BTreeSet<&str> = cycles
        .closures
        .values()
        .filter_map(|c| c.entry.as_deref())
        .collect();
    let mut entries: BTreeMap<String, SsaFunc> = BTreeMap::new();
    program.funcs.retain(|f| {
        let entry = names.contains(f.name.as_str());
        if entry {
            entries.insert(f.name.clone(), f.clone());
        }
        !entry && !cycles.is_direct(&f.name)
    });
    let by_name: HashMap<&str, &SsaFunc> =
        program.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    // The closures whose original is large: its body is not written twice, and the closure runs
    // its step instead (ADR 0264).
    let thin: BTreeSet<&String> = cycles
        .closures
        .iter()
        .filter(|(name, c)| {
            c.entry.is_some()
                && by_name
                    .get(name.as_str())
                    .is_some_and(|f| !is_raw_val_type(f.ret_type))
                && by_name.get(c.origin.as_str()).is_some_and(|f| {
                    f.blocks.iter().map(|b| b.insts.len() + 1).sum::<usize>() > MAX_COPIED_INSTS
                })
        })
        .map(|(name, _)| name)
        .collect();
    // An entry that only forwards its arguments becomes the original itself.
    for entry in entries.values_mut() {
        if let [bb] = entry.blocks.as_slice()
            && bb.insts.is_empty()
            && let SsaTerm::TailCall { func, .. } = &bb.term
            && let Some(origin) = by_name.get(func.as_str())
        {
            *entry = (*origin).clone();
        }
    }
    let mut run: Option<SsaFunc> = None;
    let mut names_in_use = func_names(program);
    for f in &mut program.funcs {
        if !thin.contains(&f.name) {
            continue;
        }
        // The loop is the same for each of them, so one function holds it.
        let SsaTerm::Br { args, .. } = &f.blocks[0].term else {
            continue;
        };
        let first = args[0];
        let run = run.get_or_insert_with(|| {
            let mut run = f.clone();
            run.name = fresh_name(&mut names_in_use, "__tramp_run");
            run.is_pub = false;
            run.step_func = None;
            run.params = vec![first];
            run.borrowed_params = BTreeSet::new();
            run.blocks[0].insts.clear();
            run
        });
        let value = first + 1;
        f.blocks.truncate(1);
        f.blocks[0].insts.push(SsaInst::Call {
            dst: value,
            func: run.name.clone(),
            args: vec![first],
        });
        f.blocks[0].term = SsaTerm::Return { val: value };
        f.vreg_types.truncate(value + 1);
        f.vreg_types[value] = ValType::Unknown;
        f.num_vregs = value + 1;
    }
    program.funcs.extend(run);
    for f in &mut program.funcs {
        if let Some(c) = cycles.closures.get(&f.name)
            && !thin.contains(&f.name)
            && let Some(mut entry) = c.entry.as_ref().and_then(|e| entries.remove(e))
        {
            entry.name.clone_from(&f.name);
            entry.step_func = f.step_func.take();
            *f = entry;
        }
    }
    let added: BTreeSet<String> = cycles
        .copies
        .iter()
        .flat_map(|(origin, c)| [origin, &c.direct])
        .chain(cycles.closures.values().filter_map(|c| c.entry.as_ref()))
        .flat_map(|n| [n.clone(), step_name(n)])
        .collect();
    drop_unreferenced(program, |f| added.contains(&f.name));
}
