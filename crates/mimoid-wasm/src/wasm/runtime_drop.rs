//! `__mimoid_dup` and `__mimoid_drop` (root ADR 0165).
//!
//! `__mimoid_drop` reclaims a cell whose reference count reaches zero with pointer reversal:
//! before descending into a child that is not the last slot, it writes the slot index into
//! the cell's `rc` word (`0x8000_0000 | i`) and the parent pointer into that slot, so the
//! walk needs no call stack proportional to the depth of the value.

use super::*;

// Locals of `__mimoid_drop` (param 0 is the value being dropped, i64).
const L_B: u32 = 1; // cell being scanned
const L_RC: u32 = 2; // scratch: reference count / thunk state
const L_T: u32 = 3; // scratch: candidate pointer / bin tag / freelist slot / slot limit
const L_BASE: u32 = 4;
const L_N: u32 = 5;
const L_I: u32 = 6; // slot index; the high bit marks "resume after returning to this cell"
const L_MASK: u32 = 7;
const L_PARENT: u32 = 8;
const L_C: u32 = 9; // child whose reference count reached zero
const L_CBASE: u32 = 10;
const L_CN: u32 = 11;
const L_CMASK: u32 = 12;
const L_BSZ: u32 = 13;
const L_TAG: u32 = 14;
const DROP_I32_LOCALS: u32 = 14;

const SCAN_MARK: i32 = 0x8000_0000_u32 as i32;

fn get(b: &mut Vec<u8>, l: u32) {
    b.push(0x20);
    write_u32_leb(b, l);
}

fn set(b: &mut Vec<u8>, l: u32) {
    b.push(0x21);
    write_u32_leb(b, l);
}

fn tee(b: &mut Vec<u8>, l: u32) {
    b.push(0x22);
    write_u32_leb(b, l);
}

fn i32c(b: &mut Vec<u8>, v: i32) {
    b.push(0x41);
    write_i32_leb(b, v);
}

fn load32(b: &mut Vec<u8>, off: u32) {
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, off);
}

fn store32(b: &mut Vec<u8>, off: u32) {
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, off);
}

fn load64(b: &mut Vec<u8>, off: u32) {
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, off);
}

fn store64(b: &mut Vec<u8>, off: u32) {
    b.push(0x37);
    write_u32_leb(b, 3);
    write_u32_leb(b, off);
}

fn br(b: &mut Vec<u8>, depth: u32) {
    b.push(0x0C);
    write_u32_leb(b, depth);
}

fn br_if(b: &mut Vec<u8>, depth: u32) {
    b.push(0x0D);
    write_u32_leb(b, depth);
}

fn open(b: &mut Vec<u8>, op: u8) {
    b.push(op);
    b.push(BLOCKTYPE_EMPTY);
}

const BLOCK: u8 = 0x02;
const LOOP: u8 = 0x03;
const IF: u8 = 0x04;
const ELSE: u8 = 0x05;
const END: u8 = 0x0B;

/// `local.set dst (local.get src)`.
fn mov(b: &mut Vec<u8>, dst: u32, src: u32) {
    get(b, src);
    set(b, dst);
}

/// Emits `local.get ptr; i32.add off`, and the end of `count` (on the stack) i64 slots there.
fn emit_slot_range(b: &mut Vec<u8>, ptr: u32, off: i32, p: u32, end: u32) {
    i32c(b, 3);
    b.push(0x74); // i32.shl
    get(b, ptr);
    i32c(b, off);
    b.push(0x6A);
    tee(b, p);
    b.push(0x6A);
    set(b, end);
}

/// `while p < end { body; p += 8 }`.
fn emit_slot_loop(b: &mut Vec<u8>, p: u32, end: u32, body: impl Fn(&mut Vec<u8>)) {
    open(b, BLOCK);
    open(b, LOOP);
    get(b, p);
    get(b, end);
    b.push(0x4F); // i32.ge_u
    br_if(b, 1);
    body(b);
    get(b, p);
    i32c(b, 8);
    b.push(0x6A);
    set(b, p);
    br(b, 0);
    b.push(END);
    b.push(END);
}

/// ADR 0252: gives the captures of a closure to the caller and releases the closure.
pub(super) fn build_rt_closure_open(rt: RtFns) -> Vec<u8> {
    // param 0: closure (i64) -> (); 1: ptr, 2: p, 3: end
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    get(&mut b, 0);
    b.push(0xA7);
    tee(&mut b, 1);
    load32(&mut b, 8);
    emit_slot_range(&mut b, 1, 32, 2, 3);
    get(&mut b, 1);
    load32(&mut b, 0);
    i32c(&mut b, 1);
    b.push(0x46); // i32.eq
    open(&mut b, IF);
    emit_slot_loop(&mut b, 2, 3, |b| {
        get(b, 2);
        b.push(0x42);
        write_i64_leb(b, 0);
        store64(b, 0);
    });
    b.push(ELSE);
    emit_slot_loop(&mut b, 2, 3, |b| {
        get(b, 2);
        load64(b, 0);
        b.push(0x10);
        write_u32_leb(b, rt.dup);
    });
    b.push(END);
    get(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(END);
    b
}

/// ADR 0252: drops the captures of a thunk and clears their slots. Bit 30 of the metadata
/// records that they are gone, so that `$rt_force` keeps an exception.
pub(super) fn build_rt_thunk_take(rt: RtFns) -> Vec<u8> {
    // param 0: thunk (i64) -> (); 1: ptr, 2: p, 3: end, 4: meta
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);
    get(&mut b, 0);
    b.push(0xA7);
    tee(&mut b, 1);
    load32(&mut b, 12);
    set(&mut b, 4);
    get(&mut b, 1);
    get(&mut b, 4);
    i32c(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    i32c(&mut b, THUNK_TAKEN);
    b.push(0x72);
    store32(&mut b, 12);
    get(&mut b, 4);
    i32c(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    emit_slot_range(&mut b, 1, 24, 2, 3);
    emit_slot_loop(&mut b, 2, 3, |b| {
        get(b, 2);
        load64(b, 0);
        get(b, 2);
        b.push(0x42);
        write_i64_leb(b, 0);
        store64(b, 0);
        b.push(0x10);
        write_u32_leb(b, rt.drop);
    });
    b.push(END);
    b
}

const THUNK_TAKEN: i32 = 0x4000_0000;

/// ADR 0252: the code of a thunk that keeps the exception that its evaluation threw.
pub(super) fn build_rt_thunk_rethrow(exc_active_gl: u32, exc_val_gl: u32) -> Vec<u8> {
    // param 0: thunk (i64) -> i64; 1: ptr
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    get(&mut b, 0);
    b.push(0xA7);
    tee(&mut b, 1);
    load64(&mut b, 24);
    b.push(0x24);
    write_u32_leb(&mut b, exc_val_gl);
    i32c(&mut b, 1);
    b.push(0x24);
    write_u32_leb(&mut b, exc_active_gl);
    get(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    store64(&mut b, 24);
    get(&mut b, 1);
    i32c(&mut b, 0xC000_0000_u32 as i32);
    store32(&mut b, 12);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(END);
    b
}

/// ADR 0252: when the thunk in the local `ptr` gave its captures away, it keeps the exception.
pub(super) fn emit_keep_exception(b: &mut Vec<u8>, ptr: u32, keep: KeepException, dup: u32) {
    get(b, ptr);
    load32(b, 12);
    i32c(b, THUNK_TAKEN);
    b.push(0x71);
    open(b, IF);
    get(b, ptr);
    b.push(0x23);
    write_u32_leb(b, keep.exc_val_gl);
    store64(b, 24);
    b.push(0x23);
    write_u32_leb(b, keep.exc_val_gl);
    b.push(0x10);
    write_u32_leb(b, dup);
    get(b, ptr);
    i32c(b, 0x8000_0001_u32 as i32);
    store32(b, 12);
    get(b, ptr);
    b.push(0x42);
    write_i64_leb(b, i64::from(keep.rethrow_table_idx));
    store64(b, 16);
    b.push(END);
}

/// ADR 0252: the adapter of a step function borrows the closure and the argument, any other
/// one consumes them; the target gets a reference for each parameter that it owns.
pub(super) fn build_owning_adapter(
    target_fn_idx: u32,
    target: &SsaFunc,
    rt: RtFns,
    closure_open: u32,
) -> Vec<u8> {
    // param 0: closure (i32), param 1: last argument (i64) -> i64; 2: result
    let arity = target.params.len();
    let step = target.returns_bounce;
    let consume = target.borrowed_params.is_empty() && !step;
    let param = |b: &mut Vec<u8>, i: usize| {
        if i + 1 == arity {
            get(b, 1);
        } else {
            get(b, 0);
            load64(b, (32 + i * 8) as u32);
        }
    };
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    if !consume {
        for i in (0..arity).filter(|i| !target.borrowed_params.contains(i)) {
            param(&mut b, i);
            b.push(0x10);
            write_u32_leb(&mut b, rt.dup);
        }
    }
    for i in 0..arity {
        param(&mut b, i);
    }
    if consume {
        get(&mut b, 0);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x10);
        write_u32_leb(&mut b, closure_open);
    }
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    if !consume && !step {
        set(&mut b, 2);
        get(&mut b, 0);
        b.push(0xAD);
        b.push(0x10);
        write_u32_leb(&mut b, rt.drop);
        get(&mut b, 1);
        b.push(0x10);
        write_u32_leb(&mut b, rt.drop);
        get(&mut b, 2);
    }
    b.push(END);
    b
}

pub(super) fn build_rt_dup(heap_init: i32, mt_meta_base: Option<i32>) -> Vec<u8> {
    // param 0: src (i64) -> (); local 1: ptr (i32), local 2: rc (i32), local 3: unused (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    // Reject negative / >32-bit integer or Float64 bitpatterns before wrapping to i32.
    get(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    get(&mut b, 0);
    b.push(0xA7); // i32.wrap_i64
    tee(&mut b, 1);
    i32c(&mut b, heap_init + 8);
    b.push(0x49); // i32.lt_u
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    get(&mut b, 1);
    i32c(&mut b, 7);
    b.push(0x71); // i32.and
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);

    if mt_meta_base.is_some() {
        open(&mut b, LOOP);
        get(&mut b, 1);
        push_atomic_load_i32(&mut b, 0);
        tee(&mut b, 2);
        i32c(&mut b, 0);
        b.push(0x4C); // i32.le_s
        open(&mut b, IF);
        b.push(0x0F);
        b.push(END);
        get(&mut b, 2);
        i32c(&mut b, i32::MAX);
        b.push(0x46); // i32.eq
        open(&mut b, IF);
        b.push(0x0F);
        b.push(END);
        get(&mut b, 1);
        get(&mut b, 2);
        get(&mut b, 2);
        i32c(&mut b, 1);
        b.push(0x6A); // i32.add
        push_atomic_rmw_cmpxchg_i32(&mut b, 0);
        get(&mut b, 2);
        b.push(0x47); // prev != rc
        br_if(&mut b, 0);
        b.push(END);
        b.push(END);
        return b;
    }

    get(&mut b, 1);
    load32(&mut b, 0);
    tee(&mut b, 2);
    i32c(&mut b, 0);
    b.push(0x4C); // i32.le_s
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    get(&mut b, 2);
    i32c(&mut b, i32::MAX);
    b.push(0x46); // i32.eq
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    get(&mut b, 1);
    get(&mut b, 2);
    i32c(&mut b, 1);
    b.push(0x6A); // i32.add
    store32(&mut b, 0);
    b.push(END);
    b
}

/// `dec_to_zero(local 0)`: decrements the reference count of the heap cell named by the
/// `i64` in local 0 and sets `out` to the cell address when the count reached zero, and to
/// `0` otherwise (not a heap pointer, `rc <= 0`, or immortal). Calls no function.
fn emit_dec_to_zero(b: &mut Vec<u8>, heap_init: i32, is_mt: bool, out: u32) {
    i32c(b, 0);
    set(b, out);
    open(b, BLOCK);
    get(b, 0);
    b.push(0x42);
    write_i64_leb(b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    br_if(b, 0);
    get(b, 0);
    b.push(0xA7); // i32.wrap_i64
    tee(b, L_T);
    i32c(b, heap_init + 8);
    b.push(0x49); // i32.lt_u
    br_if(b, 0);
    get(b, L_T);
    i32c(b, 7);
    b.push(0x71); // i32.and
    br_if(b, 0);
    if is_mt {
        open(b, LOOP);
        get(b, L_T);
        push_atomic_load_i32(b, 0);
        tee(b, L_RC);
        i32c(b, 0);
        b.push(0x4C); // i32.le_s
        br_if(b, 1);
        get(b, L_RC);
        i32c(b, i32::MAX);
        b.push(0x46); // i32.eq
        br_if(b, 1);
        get(b, L_T);
        get(b, L_RC);
        get(b, L_RC);
        i32c(b, 1);
        b.push(0x6B); // i32.sub
        push_atomic_rmw_cmpxchg_i32(b, 0);
        get(b, L_RC);
        b.push(0x47); // prev != rc
        br_if(b, 0);
        b.push(END);
        // Only the thread that observed rc == 1 before decrementing reclaims the cell.
        get(b, L_RC);
        i32c(b, 1);
        b.push(0x47); // i32.ne
        br_if(b, 0);
    } else {
        get(b, L_T);
        load32(b, 0);
        tee(b, L_RC);
        i32c(b, 0);
        b.push(0x4C); // i32.le_s
        br_if(b, 0);
        get(b, L_RC);
        i32c(b, i32::MAX);
        b.push(0x46); // i32.eq
        br_if(b, 0);
        get(b, L_T);
        get(b, L_RC);
        i32c(b, 1);
        b.push(0x6B); // i32.sub
        tee(b, L_RC);
        store32(b, 0);
        get(b, L_RC);
        br_if(b, 0);
    }
    mov(b, out, L_T);
    b.push(END);
}

/// Sets `L_T` to the bin tag `[cell - 8]` and `L_BSZ` to the block size (`0` when unknown).
fn emit_block_size(b: &mut Vec<u8>, cell: u32, gl_heap_in_use: Option<u32>) {
    get(b, cell);
    i32c(b, 8);
    b.push(0x6B); // i32.sub
    load32(b, 0);
    tee(b, L_T);
    i32c(b, 8);
    b.push(0x49); // i32.lt_u
    open(b, IF);
    open(b, BLOCK);
    for (idx, &sz) in [16i32, 24, 32, 48, 64, 96, 128].iter().enumerate() {
        get(b, L_T);
        i32c(b, idx as i32);
        b.push(0x46); // i32.eq
        open(b, IF);
        i32c(b, sz);
        set(b, L_BSZ);
        br(b, 1);
        b.push(END);
    }
    i32c(b, 256);
    set(b, L_BSZ);
    b.push(END);
    b.push(ELSE);
    if gl_heap_in_use.is_some() {
        get(b, L_T);
        i32c(b, -1);
        b.push(0x46); // i32.eq
        get(b, cell);
        i32c(b, 4);
        b.push(0x6B); // i32.sub
        load32(b, 0);
        i32c(b, 0x4D49_4D4F_u32 as i32);
        b.push(0x46); // i32.eq
        b.push(0x71); // i32.and
        open(b, IF);
        get(b, cell);
        i32c(b, 16);
        b.push(0x6B); // i32.sub
        load32(b, 0);
        set(b, L_BSZ);
        b.push(ELSE);
        i32c(b, 0);
        set(b, L_BSZ);
        b.push(END);
    } else {
        i32c(b, 0);
        set(b, L_BSZ);
    }
    b.push(END);
}

/// Returns `cell` to the allocator: subtracts its block size from `heap_in_use` and pushes it
/// onto `freelist[bin_tag]` when the bin tag is below 8.
fn emit_free(
    b: &mut Vec<u8>,
    cell: u32,
    freelist_base: i32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) {
    emit_block_size(b, cell, gl_heap_in_use);
    if let Some(mt_base) = mt_meta_base {
        if gl_heap_in_use.is_some() {
            get(b, L_BSZ);
            open(b, IF);
            i32c(b, mt_base + 12);
            get(b, L_BSZ);
            push_atomic_rmw_sub_i32(b, 0);
            b.push(0x1A); // drop
            b.push(END);
        }
    } else if let Some(g) = gl_heap_in_use {
        get(b, L_BSZ);
        open(b, IF);
        b.push(0x23);
        write_u32_leb(b, g);
        get(b, L_BSZ);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x5A); // i64.ge_u
        open(b, IF);
        b.push(0x23);
        write_u32_leb(b, g);
        get(b, L_BSZ);
        b.push(0xAD);
        b.push(0x7D); // i64.sub
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(ELSE);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(END);
        b.push(END);
    }

    get(b, L_T);
    i32c(b, 8);
    b.push(0x49); // i32.lt_u
    open(b, IF);
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_lock(b, mt_base + 4);
    }
    i32c(b, freelist_base);
    get(b, L_T);
    i32c(b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
    set(b, L_T); // slot_addr
    get(b, cell);
    get(b, L_T);
    load32(b, 0); // old_head
    store32(b, 8); // [cell + 8] = old_head
    get(b, L_T);
    get(b, cell);
    store32(b, 0); // [slot_addr] = cell
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_unlock(b, mt_base + 4);
    }
    b.push(END);
}

/// `shape(cell)`: sets `base`, `n`, and `mask` so that slot `i < n` lives at `cell + base + 8 i`
/// and is dropped when `i >= 32 || (mask >> i) & 1 != 0` (root ADR 0165, "アルゴリズム").
/// Slots that end past a known block size are excluded from `n`.
fn emit_shape(
    b: &mut Vec<u8>,
    cell: u32,
    base: u32,
    n: u32,
    mask: u32,
    gl_heap_in_use: Option<u32>,
) {
    emit_block_size(b, cell, gl_heap_in_use);
    get(b, cell);
    load32(b, 4);
    set(b, L_TAG);
    open(b, BLOCK);

    // TAG_CLOSURE: cap_count captures from +32, all traced.
    get(b, L_TAG);
    i32c(b, TAG_CLOSURE);
    b.push(0x46);
    open(b, IF);
    i32c(b, 32);
    set(b, base);
    get(b, cell);
    load32(b, 8);
    set(b, n);
    i32c(b, -1);
    set(b, mask);
    br(b, 1);
    b.push(END);

    // TAG_TRAMP_MORE: cap_count captures from +24, skipping bits set in non_ptr_mask.
    get(b, L_TAG);
    i32c(b, TAG_TRAMP_MORE as i32);
    b.push(0x46);
    open(b, IF);
    i32c(b, 24);
    set(b, base);
    get(b, cell);
    load32(b, 8);
    set(b, n);
    get(b, cell);
    load32(b, 12);
    i32c(b, -1);
    b.push(0x73); // i32.xor
    set(b, mask);
    br(b, 1);
    b.push(END);

    // TAG_MUTARRAY: len elements from +16, all traced.
    get(b, L_TAG);
    i32c(b, TAG_MUTARRAY);
    b.push(0x46);
    open(b, IF);
    i32c(b, 16);
    set(b, base);
    get(b, cell);
    load32(b, 8);
    set(b, n);
    i32c(b, -1);
    set(b, mask);
    br(b, 1);
    b.push(END);

    // TAG_THUNK: captures when unforced, the result when evaluated and result-traced.
    get(b, L_TAG);
    i32c(b, TAG_THUNK as i32);
    b.push(0x46);
    open(b, IF);
    i32c(b, 24);
    set(b, base);
    i32c(b, -1);
    set(b, mask);
    i32c(b, 0);
    set(b, n);
    get(b, cell);
    load32(b, 8);
    tee(b, L_RC);
    i32c(b, THUNK_STATE_UNFORCED as i32);
    b.push(0x46);
    open(b, IF);
    get(b, cell);
    load32(b, 12);
    i32c(b, 0x7FFF_FFFF);
    b.push(0x71);
    set(b, n);
    b.push(ELSE);
    get(b, L_RC);
    i32c(b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    open(b, IF);
    // (meta & 0x8000_0000) != 0 && (block_sz == 0 || block_sz >= 32)
    get(b, cell);
    load32(b, 12);
    i32c(b, SCAN_MARK);
    b.push(0x71); // i32.and
    i32c(b, 0);
    b.push(0x47); // i32.ne
    get(b, L_BSZ);
    b.push(0x45); // i32.eqz
    get(b, L_BSZ);
    i32c(b, 32);
    b.push(0x4F); // i32.ge_u
    b.push(0x72); // i32.or
    b.push(0x71); // i32.and
    set(b, n);
    b.push(END);
    b.push(END);
    br(b, 1);
    b.push(END);

    // Other tags: fields from +16 under ptr_mask; constructors with arity > 32 trace every
    // field at index 32 and above.
    i32c(b, 16);
    set(b, base);
    get(b, cell);
    load32(b, 12);
    set(b, mask);
    get(b, cell);
    load32(b, 8);
    tee(b, n);
    i32c(b, 32);
    b.push(0x4B); // i32.gt_u
    for &non_con_tag in &[
        TAG_BYTEARRAY,
        TAG_STRING,
        TAG_BIGINT as i32,
        TAG_BOXED_I64 as i32,
        TAG_BOXED_F64 as i32,
        TAG_HOST_OPAQUE as i32,
        TAG_TRAMP_DONE as i32,
    ] {
        get(b, L_TAG);
        i32c(b, non_con_tag);
        b.push(0x47); // i32.ne
        b.push(0x71); // i32.and
    }
    b.push(0x45); // i32.eqz
    open(b, IF);
    i32c(b, 32);
    get(b, mask);
    b.push(0x67); // i32.clz
    b.push(0x6B); // i32.sub
    set(b, n);
    b.push(END);
    b.push(END);

    // Clamp n to the slots that fit in a known block size.
    get(b, L_BSZ);
    open(b, IF);
    get(b, L_BSZ);
    get(b, base);
    i32c(b, 8);
    b.push(0x6A); // i32.add
    b.push(0x49); // i32.lt_u
    open(b, IF);
    i32c(b, 0);
    set(b, n);
    b.push(ELSE);
    get(b, L_BSZ);
    get(b, base);
    b.push(0x6B); // i32.sub
    i32c(b, 3);
    b.push(0x76); // i32.shr_u
    set(b, L_T);
    get(b, n);
    get(b, L_T);
    get(b, n);
    get(b, L_T);
    b.push(0x49); // i32.lt_u
    b.push(0x1B); // select
    set(b, n);
    b.push(END);
    b.push(END);
}

/// Pushes `cell + base + (idx << 3)`.
fn emit_slot_addr(b: &mut Vec<u8>, cell: u32, base: u32, idx: u32) {
    get(b, cell);
    get(b, base);
    b.push(0x6A);
    get(b, idx);
    i32c(b, 3);
    b.push(0x74); // i32.shl
    b.push(0x6A);
}

pub(super) fn build_rt_drop(
    heap_init: i32,
    freelist_base: i32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) -> Vec<u8> {
    let is_mt = mt_meta_base.is_some();
    let free = |b: &mut Vec<u8>, cell: u32| {
        emit_free(b, cell, freelist_base, gl_heap_in_use, mt_meta_base);
    };
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, DROP_I32_LOCALS);
    b.push(VALTYPE_I32);

    emit_dec_to_zero(&mut b, heap_init, is_mt, L_B);
    get(&mut b, L_B);
    b.push(0x45); // i32.eqz
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    i32c(&mut b, 0);
    set(&mut b, L_PARENT);
    i32c(&mut b, 0);
    set(&mut b, L_I);

    open(&mut b, LOOP); // reshape: (re)compute shape(b)
    emit_shape(&mut b, L_B, L_BASE, L_N, L_MASK, gl_heap_in_use);
    // Returning to a parent: L_I holds its scan word; restore the grandparent from the slot.
    get(&mut b, L_I);
    i32c(&mut b, 0);
    b.push(0x48); // i32.lt_s
    open(&mut b, IF);
    get(&mut b, L_I);
    i32c(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    set(&mut b, L_I);
    emit_slot_addr(&mut b, L_B, L_BASE, L_I);
    load64(&mut b, 0);
    b.push(0xA7); // i32.wrap_i64
    set(&mut b, L_PARENT);
    get(&mut b, L_I);
    i32c(&mut b, 1);
    b.push(0x6A);
    set(&mut b, L_I);
    b.push(END);

    open(&mut b, BLOCK); // cell_done
    open(&mut b, LOOP); // scan
    get(&mut b, L_I);
    get(&mut b, L_N);
    b.push(0x4F); // i32.ge_u
    br_if(&mut b, 1);
    // is_ptr(i) = i >= 32 || (mask >> i) & 1
    get(&mut b, L_I);
    i32c(&mut b, 32);
    b.push(0x4F); // i32.ge_u
    get(&mut b, L_MASK);
    get(&mut b, L_I);
    b.push(0x76); // i32.shr_u
    i32c(&mut b, 1);
    b.push(0x71);
    b.push(0x72); // i32.or
    open(&mut b, IF);
    emit_slot_addr(&mut b, L_B, L_BASE, L_I);
    load64(&mut b, 0);
    set(&mut b, 0);
    emit_dec_to_zero(&mut b, heap_init, is_mt, L_C);
    get(&mut b, L_C);
    open(&mut b, IF);
    emit_shape(&mut b, L_C, L_CBASE, L_CN, L_CMASK, gl_heap_in_use);
    get(&mut b, L_CN);
    b.push(0x45); // i32.eqz
    open(&mut b, IF);
    // A child without slots is freed without descending.
    free(&mut b, L_C);
    b.push(ELSE);
    get(&mut b, L_I);
    i32c(&mut b, 1);
    b.push(0x6A);
    get(&mut b, L_N);
    b.push(0x49); // i32.lt_u
    open(&mut b, IF);
    // Not the last slot: record the slot index and the parent, then descend.
    get(&mut b, L_B);
    i32c(&mut b, SCAN_MARK);
    get(&mut b, L_I);
    b.push(0x72); // i32.or
    store32(&mut b, 0);
    emit_slot_addr(&mut b, L_B, L_BASE, L_I);
    get(&mut b, L_PARENT);
    b.push(0xAD); // i64.extend_i32_u
    store64(&mut b, 0);
    mov(&mut b, L_PARENT, L_B);
    b.push(ELSE);
    // The last slot: nothing is left to scan in b, so free it before descending.
    free(&mut b, L_B);
    b.push(END);
    mov(&mut b, L_B, L_C);
    mov(&mut b, L_BASE, L_CBASE);
    mov(&mut b, L_N, L_CN);
    mov(&mut b, L_MASK, L_CMASK);
    i32c(&mut b, 0);
    set(&mut b, L_I);
    br(&mut b, 3); // continue scan
    b.push(END);
    b.push(END);
    b.push(END);
    get(&mut b, L_I);
    i32c(&mut b, 1);
    b.push(0x6A);
    set(&mut b, L_I);
    br(&mut b, 0);
    b.push(END); // scan
    b.push(END); // cell_done

    free(&mut b, L_B);
    get(&mut b, L_PARENT);
    b.push(0x45); // i32.eqz
    open(&mut b, IF);
    b.push(0x0F);
    b.push(END);
    mov(&mut b, L_B, L_PARENT);
    get(&mut b, L_B);
    load32(&mut b, 0);
    set(&mut b, L_I);
    br(&mut b, 0); // reshape
    b.push(END); // reshape
    b.push(END);
    b
}
