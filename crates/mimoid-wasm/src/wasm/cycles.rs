//! WebAssembly code of the cycle collection (ADR 0209), from the routines of
//! [`mimoid_ir::cycle_rt`].
//!
//! Linear memory cannot be given back, so the lists and records of the collection come from
//! blocks of `2^k` bytes, and the free ones wait on one list for each `k`.

use super::runtime_drop::{
    BLOCK, END, IF, LOOP, br, br_if, get, i32c, load32, load64, open, set, store32, store64, tee,
};
use super::*;
use crate::wasm_embed::{GL_HEAP_BASE, GL_HEAP_LIMIT, GL_HEAP_PTR, push_grow_memory};
use mimoid_ir::cycle_rt::{CYCLE_STATE_BYTES, CycleWord, Opnd, RtBin, RtCmp, RtFunc, RtOp, Var};

const BLOCK_CLASSES: usize = 32;

/// Bytes of static data that the collection uses: its state, then the heads of the free lists.
pub(super) const CYCLE_DATA_BYTES: usize = CYCLE_STATE_BYTES + BLOCK_CLASSES * 4;

/// Functions of the collection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CycleFns {
    pub(super) new: u32,
    pub(super) unlink: u32,
    pub(super) collect: u32,
    pub(super) blocks_new: u32,
    pub(super) blocks_free: u32,
    pub(super) free_cell: u32,
}

struct Lower {
    b: Vec<u8>,
    fns: CycleFns,
    drop_fn: u32,
    gl_heap_in_use: u32,
    /// Address of the state.
    state: i32,
    /// Number of open labels.
    depth: u32,
    /// `depth` inside the block of each open loop; its loop label is one deeper.
    loops: Vec<u32>,
}

/// The body of a function with `params` (0 or 1) parameters.
pub(super) fn build_routine(
    f: &RtFunc,
    params: usize,
    fns: CycleFns,
    drop_fn: u32,
    gl_heap_in_use: u32,
    state: i32,
) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, (f.num_vars - params) as u32);
    b.push(VALTYPE_I64);
    let mut lower = Lower {
        b,
        fns,
        drop_fn,
        gl_heap_in_use,
        state,
        depth: 0,
        loops: Vec::new(),
    };
    lower.ops(&f.body);
    lower.b.push(END);
    lower.b
}

fn i64c(b: &mut Vec<u8>, v: i64) {
    b.push(0x42);
    write_i64_leb(b, v);
}

pub(super) fn call(b: &mut Vec<u8>, f: u32) {
    b.push(0x10);
    write_u32_leb(b, f);
}

fn global_get(b: &mut Vec<u8>, g: u32) {
    b.push(0x23);
    write_u32_leb(b, g);
}

impl Lower {
    fn get(&mut self, v: Var) {
        get(&mut self.b, v as u32);
    }

    fn set(&mut self, v: Var) {
        set(&mut self.b, v as u32);
    }

    fn addr(&mut self, v: Var) {
        self.get(v);
        self.b.push(0xA7); // i32.wrap_i64
    }

    fn opnd(&mut self, o: Opnd) {
        match o {
            Opnd::V(v) => self.get(v),
            Opnd::I(i) => i64c(&mut self.b, i),
        }
    }

    fn state_addr(&mut self, w: CycleWord) {
        i32c(&mut self.b, self.state + w as i32 * 8);
    }

    fn ops(&mut self, ops: &[RtOp]) {
        for op in ops {
            self.op(op);
        }
    }

    fn op(&mut self, op: &RtOp) {
        match op {
            RtOp::Set(d, s) => {
                self.opnd(*s);
                self.set(*d);
            }
            RtOp::Bin(op, d, a, b) => {
                self.get(*a);
                self.opnd(*b);
                self.b.push(match op {
                    RtBin::Add => 0x7C,
                    RtBin::Sub => 0x7D,
                    RtBin::And => 0x83,
                    RtBin::Or => 0x84,
                    RtBin::Shl => 0x86,
                    RtBin::Shr => 0x88,
                });
                self.set(*d);
            }
            RtOp::BitLen32(d, s) => {
                i64c(&mut self.b, 64);
                self.get(*s);
                self.b.push(0x79); // i64.clz
                self.b.push(0x7D); // i64.sub
                self.set(*d);
            }
            RtOp::Load64(d, a, off) => {
                self.addr(*a);
                load64(&mut self.b, *off as u32);
                self.set(*d);
            }
            RtOp::Load32(d, a, off) => {
                self.addr(*a);
                load32(&mut self.b, *off as u32);
                self.b.push(0xAD); // i64.extend_i32_u
                self.set(*d);
            }
            RtOp::Store64(a, off, s) => {
                self.addr(*a);
                self.get(*s);
                store64(&mut self.b, *off as u32);
            }
            RtOp::Store32(a, off, s) => {
                self.addr(*a);
                self.addr(*s);
                store32(&mut self.b, *off as u32);
            }
            RtOp::LoadState(d, w) => {
                self.state_addr(*w);
                load64(&mut self.b, 0);
                self.set(*d);
            }
            RtOp::StoreState(w, s) => {
                self.state_addr(*w);
                self.get(*s);
                store64(&mut self.b, 0);
            }
            RtOp::HeapUsed(d) => {
                global_get(&mut self.b, self.gl_heap_in_use);
                self.set(*d);
            }
            RtOp::If(c, a, b, yes, no) => {
                self.get(*a);
                self.opnd(*b);
                self.b.push(match c {
                    RtCmp::Eq => 0x51,
                    RtCmp::Ne => 0x52,
                    RtCmp::Lt => 0x54, // i64.lt_u
                    RtCmp::Ge => 0x5A, // i64.ge_u
                });
                // A lone jump becomes one conditional branch.
                if let ([jump], []) = (yes.as_slice(), no.as_slice())
                    && let Some(label) = self.jump_target(jump)
                {
                    br_if(&mut self.b, label);
                    return;
                }
                open(&mut self.b, IF);
                self.depth += 1;
                self.ops(yes);
                if !no.is_empty() {
                    self.b.push(0x05); // else
                    self.ops(no);
                }
                self.b.push(END);
                self.depth -= 1;
            }
            RtOp::Loop(body) => {
                open(&mut self.b, BLOCK);
                open(&mut self.b, LOOP);
                self.loops.push(self.depth + 1);
                self.depth += 2;
                self.ops(body);
                br(&mut self.b, 0);
                self.b.extend([END, END]);
                self.depth -= 2;
                self.loops.pop();
            }
            RtOp::Break(_) | RtOp::Continue(_) => {
                let label = self.jump_target(op).expect("jump");
                br(&mut self.b, label);
            }
            RtOp::Return => self.b.push(0x0F),
            RtOp::PagesNew(d, bytes) => {
                self.get(*bytes);
                call(&mut self.b, self.fns.blocks_new);
                self.set(*d);
            }
            RtOp::PagesFree(a, bytes) => {
                self.get(*a);
                self.get(*bytes);
                call(&mut self.b, self.fns.blocks_free);
            }
            RtOp::FreeCell(v) => {
                self.get(*v);
                call(&mut self.b, self.fns.free_cell);
            }
            RtOp::Drop(v) => {
                self.get(*v);
                call(&mut self.b, self.drop_fn);
            }
            RtOp::Collect => call(&mut self.b, self.fns.collect),
            RtOp::Trap => self.b.push(0x00),
        }
    }

    /// The relative label of a jump out of or to the start of an open loop.
    fn jump_target(&self, op: &RtOp) -> Option<u32> {
        let open = |n: usize| self.loops[self.loops.len() - 1 - n];
        match op {
            RtOp::Break(n) => Some(self.depth - open(*n)),
            RtOp::Continue(n) => Some(self.depth - open(*n) - 1),
            _ => None,
        }
    }
}

/// Sets the local `k` to the class of the size in the `i64` parameter `bytes`.
fn emit_class(b: &mut Vec<u8>, bytes: u32, k: u32) {
    i64c(b, 64);
    get(b, bytes);
    i64c(b, 1);
    b.push(0x7D); // i64.sub
    b.push(0x79); // i64.clz
    b.push(0x7D); // i64.sub
    b.push(0xA7); // i32.wrap_i64
    set(b, k);
}

/// Pushes the address of the free list of the class `k`.
fn emit_head(b: &mut Vec<u8>, state: i32, k: u32) {
    i32c(b, state + CYCLE_STATE_BYTES as i32);
    get(b, k);
    i32c(b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
}

fn return_zero(b: &mut Vec<u8>) {
    i64c(b, 0);
    b.push(0x0F);
}

/// `blocks_new(bytes) -> address`, or 0 when no memory is left. Not part of `heap_in_use`.
pub(super) fn build_blocks_new(state: i32, has_heap_limit: bool) -> Vec<u8> {
    const K: u32 = 1;
    const CUR: u32 = 2;
    const NEXT: u32 = 3;
    const MISSING: u32 = 4;
    let mut out = Vec::new();
    let b = &mut out;
    write_u32_leb(b, 1);
    write_u32_leb(b, 4);
    b.push(VALTYPE_I32);
    emit_class(b, 0, K);
    get(b, K);
    i32c(b, 30);
    b.push(0x4B); // i32.gt_u
    open(b, IF);
    return_zero(b);
    b.push(END);

    emit_head(b, state, K);
    load32(b, 0);
    tee(b, CUR);
    open(b, IF);
    emit_head(b, state, K);
    get(b, CUR);
    load32(b, 0);
    store32(b, 0);
    get(b, CUR);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x0F);
    b.push(END);

    global_get(b, GL_HEAP_PTR);
    tee(b, CUR);
    i32c(b, 1);
    get(b, K);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
    tee(b, NEXT);
    i32c(b, 65535);
    b.push(0x6A); // i32.add
    get(b, CUR);
    b.push(0x49); // i32.lt_u, when the end wraps around
    open(b, IF);
    return_zero(b);
    b.push(END);

    if has_heap_limit {
        open(b, BLOCK);
        global_get(b, GL_HEAP_LIMIT);
        i64c(b, 0);
        b.push(0x57); // i64.le_s
        br_if(b, 0);
        get(b, NEXT);
        global_get(b, GL_HEAP_BASE);
        b.push(0x6B); // i32.sub
        b.push(0xAD); // i64.extend_i32_u
        global_get(b, GL_HEAP_LIMIT);
        b.push(0x58); // i64.le_u
        br_if(b, 0);
        return_zero(b);
        b.push(END);
    }

    get(b, NEXT);
    i32c(b, 65535);
    b.push(0x6A); // i32.add
    i32c(b, 16);
    b.push(0x76); // i32.shr_u
    tee(b, MISSING);
    b.extend([0x3F, 0x00]); // memory.size
    b.push(0x4B); // i32.gt_u
    open(b, IF);
    get(b, MISSING);
    b.extend([0x3F, 0x00]);
    b.push(0x6B); // i32.sub
    set(b, MISSING);
    push_grow_memory(b, MISSING);
    return_zero(b);
    b.push(END);
    b.push(END);

    get(b, NEXT);
    b.push(0x24); // global.set
    write_u32_leb(b, GL_HEAP_PTR);
    get(b, CUR);
    b.push(0xAD); // i64.extend_i32_u
    b.push(END);
    out
}

/// `blocks_free(address, bytes)`.
pub(super) fn build_blocks_free(state: i32) -> Vec<u8> {
    const K: u32 = 2;
    let mut out = Vec::new();
    let b = &mut out;
    write_u32_leb(b, 1);
    write_u32_leb(b, 1);
    b.push(VALTYPE_I32);
    emit_class(b, 1, K);
    get(b, 0);
    b.push(0xA7); // i32.wrap_i64
    emit_head(b, state, K);
    load32(b, 0);
    store32(b, 0);
    emit_head(b, state, K);
    get(b, 0);
    b.push(0xA7);
    store32(b, 0);
    b.push(END);
    out
}

/// Clears the data of the collection, for `__mimoid_reset_heap`: its blocks lie in the heap.
pub(super) fn reset_instrs(state: i32) -> Vec<u8> {
    let mut b = Vec::new();
    for off in (0..CYCLE_DATA_BYTES as u32).step_by(8) {
        i32c(&mut b, state);
        i64c(&mut b, 0);
        store64(&mut b, off);
    }
    b
}

/// Returns the address of the state, in outputs that check themselves.
pub(super) fn build_state_address(state: i32) -> Vec<u8> {
    let mut b = vec![0];
    i32c(&mut b, state);
    b.push(END);
    b
}
