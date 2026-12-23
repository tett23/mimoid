use crate::wasm::{
    BLOCKTYPE_EMPTY, DATA_BASE, VALTYPE_I32, VALTYPE_I64, write_i32_leb, write_i64_leb,
    write_u32_leb,
};
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{RuntimeFailure, TAG_BIGINT, TAG_HOST_OPAQUE};

pub(crate) const SCRATCH_RESERVED_BYTES: i32 = 2560;
pub(crate) const SCRATCH_HOST_COST_ADDR: i32 = DATA_BASE;
pub(crate) const SCRATCH_LHS_ADDR: i32 = DATA_BASE + 16;
pub(crate) const SCRATCH_RHS_ADDR: i32 = DATA_BASE + 544;
pub(crate) const SCRATCH_OUT_ADDR: i32 = DATA_BASE + 1072;

// Globals when metering_active is enabled:
// 0 = $heap_ptr (i32)
// 1 = $fuel (i64)
// 2 = $depth (i32)
// 3 = $depth_limit (i32)
// 4 = $heap_limit (i64)
// 5 = $error (i32)
// 6 = $heap_base (i32, immutable)
pub(crate) const GL_HEAP_PTR: u32 = 0;
pub(crate) const GL_FUEL: u32 = 1;
pub(crate) const GL_DEPTH: u32 = 2;
pub(crate) const GL_DEPTH_LIMIT: u32 = 3;
pub(crate) const GL_HEAP_LIMIT: u32 = 4;
pub(crate) const GL_ERROR: u32 = 5;
pub(crate) const GL_HEAP_BASE: u32 = 6;

pub(crate) const ERR_STEP_LIMIT: i32 = 1;
pub(crate) const ERR_DEPTH_LIMIT: i32 = 2;
pub(crate) const ERR_CYCLIC_THUNK: i32 = 3;
pub(crate) const ERR_HEAP_LIMIT: i32 = 4;
pub(crate) const ERR_HOST_EFFECT: i32 = 5;
pub(crate) const ERR_NUMERIC_OVERFLOW: i32 = 6;
pub(crate) const ERR_MATCH_FAIL: i32 = 7;
pub(crate) const ERR_ASSUME_FAIL: i32 = 8;
pub(crate) const ERR_UNCAUGHT_EXCEPTION: i32 = 9;
pub(crate) const ERR_DIVISION_BY_ZERO: i32 = 10;
pub(crate) const ERR_INTEGER_OUT_OF_RANGE: i32 = 11;
pub(crate) const ERR_FIXED_WIDTH_OVERFLOW: i32 = 12;
pub(crate) const ERR_INVALID_CHAR: i32 = 13;

/// Wasm error value stored for a runtime failure (root ADR 0163, 0170, 0191).
pub(crate) const fn wasm_runtime_fail_code(kind: RuntimeFailure) -> i32 {
    match kind {
        RuntimeFailure::MatchFail => ERR_MATCH_FAIL,
        RuntimeFailure::AssumeFail => ERR_ASSUME_FAIL,
        RuntimeFailure::NumericOverflow => ERR_NUMERIC_OVERFLOW,
        RuntimeFailure::DivisionByZero => ERR_DIVISION_BY_ZERO,
        RuntimeFailure::IntegerOutOfRange => ERR_INTEGER_OUT_OF_RANGE,
        RuntimeFailure::FixedWidthOverflow => ERR_FIXED_WIDTH_OVERFLOW,
        RuntimeFailure::InvalidChar => ERR_INVALID_CHAR,
    }
}

/// WASI P1 executable data used to write a runtime-failure message (root ADR 0163, 0170).
#[derive(Debug, Clone)]
pub(crate) struct WasmRuntimeFailExe {
    pub(crate) fd_write: u32,
    pub(crate) proc_exit: u32,
    /// Address of the `(ptr, len)` iovec of the message of each failure the program can report.
    pub(crate) iovs: Vec<(RuntimeFailure, i32)>,
    pub(crate) nwritten: i32,
}

/// Stops the program with the error value in its parameter (root ADR 0163, 0170).
///
/// Records the value in `$error`. A WASI P1 executable then writes the matching message to fd 2
/// and exits with `MIMOID_EXIT_RUNTIME_ERROR`; every other output traps. Neither allocates nor
/// forces.
pub(crate) fn build_rt_runtime_fail(
    gl_error: Option<u32>,
    exe: Option<&WasmRuntimeFailExe>,
) -> Vec<u8> {
    // params: (err: i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    if let Some(g) = gl_error {
        push_local_get(&mut b, 0);
        push_global_set(&mut b, g);
    }
    if let Some(exe) = exe {
        for &(kind, iov) in &exe.iovs {
            push_local_get(&mut b, 0);
            push_i32_const(&mut b, wasm_runtime_fail_code(kind));
            b.push(0x46); // i32.eq
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            push_i32_const(&mut b, 2);
            push_i32_const(&mut b, iov);
            push_runtime_error_exit(&mut b, exe.nwritten, exe.fd_write, exe.proc_exit);
            b.push(0x0B);
        }
    }
    b.push(0x00);
    b.push(0x0B);
    b
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostImportSpec {
    pub module: String,
    pub name: String,
    pub param_count: usize,
    pub metered: bool,
    pub purity: Purity,
}

fn push_i32_const(b: &mut Vec<u8>, v: i32) {
    b.push(0x41);
    write_i32_leb(b, v);
}

fn push_i64_const(b: &mut Vec<u8>, v: i64) {
    b.push(0x42);
    write_i64_leb(b, v);
}

fn push_local_get(b: &mut Vec<u8>, idx: u32) {
    b.push(0x20);
    write_u32_leb(b, idx);
}

fn push_local_set(b: &mut Vec<u8>, idx: u32) {
    b.push(0x21);
    write_u32_leb(b, idx);
}

fn push_local_tee(b: &mut Vec<u8>, idx: u32) {
    b.push(0x22);
    write_u32_leb(b, idx);
}

fn push_global_get(b: &mut Vec<u8>, idx: u32) {
    b.push(0x23);
    write_u32_leb(b, idx);
}

fn push_global_set(b: &mut Vec<u8>, idx: u32) {
    b.push(0x24);
    write_u32_leb(b, idx);
}

fn push_call(b: &mut Vec<u8>, fn_idx: u32) {
    b.push(0x10);
    write_u32_leb(b, fn_idx);
}

fn push_load_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

fn push_load_i64(b: &mut Vec<u8>, offset: u32) {
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, offset);
}

fn push_store_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

fn push_store_i64(b: &mut Vec<u8>, offset: u32) {
    b.push(0x37);
    write_u32_leb(b, 3);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_load_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x10); // i32.atomic.load
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_store_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x17); // i32.atomic.store
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_rmw_add_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x1E); // i32.atomic.rmw.add
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_rmw_sub_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x25); // i32.atomic.rmw.sub
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_rmw_cmpxchg_i32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x48); // i32.atomic.rmw.cmpxchg
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_wait32(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x01); // memory.atomic.wait32
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn push_atomic_notify(b: &mut Vec<u8>, offset: u32) {
    b.push(0xFE);
    write_u32_leb(b, 0x00); // memory.atomic.notify
    write_u32_leb(b, 2);
    write_u32_leb(b, offset);
}

pub(crate) fn emit_wasm_spin_lock(b: &mut Vec<u8>, lock_addr: i32) {
    b.push(0x03); // loop
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(b, lock_addr);
    push_i32_const(b, 0);
    push_i32_const(b, 1);
    push_atomic_rmw_cmpxchg_i32(b, 0);
    b.push(0x0D); // br_if 0 (if prev != 0, keep spinning)
    write_u32_leb(b, 0);
    b.push(0x0B); // end loop
}

pub(crate) fn emit_wasm_spin_unlock(b: &mut Vec<u8>, lock_addr: i32) {
    push_i32_const(b, lock_addr);
    push_i32_const(b, 0);
    push_atomic_store_i32(b, 0);
}

/// Pages that `memory.grow` adds at least, because V8 is slow when it grows one page at a time.
const GROW_PAGES: i32 = 16;

/// Grows memory by the pages in the local `missing` or by `GROW_PAGES`, whichever is more, and then
/// by `missing` alone if that fails (ADR 0222). Opens an `if` that runs when both have failed.
pub(crate) fn push_grow_memory(b: &mut Vec<u8>, missing: u32) {
    push_local_get(b, missing);
    push_i32_const(b, GROW_PAGES);
    push_local_get(b, missing);
    push_i32_const(b, GROW_PAGES);
    b.push(0x4B); // i32.gt_u
    b.push(0x1B); // select
    b.push(0x40);
    b.push(0x00); // memory.grow
    push_i32_const(b, -1);
    b.push(0x46); // == -1
    b.push(0x04);
    b.push(VALTYPE_I32);
    push_local_get(b, missing);
    b.push(0x40);
    b.push(0x00); // memory.grow
    push_i32_const(b, -1);
    b.push(0x46); // == -1
    b.push(0x05);
    push_i32_const(b, 0);
    b.push(0x0B);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
}

/// Allocator checking fuel and heap upper bound before bumping `$heap_ptr` or calling `memory.grow`.
pub(crate) fn build_rt_list_range_precheck(alloc_fn: u32, consume_fn: u32) -> Vec<u8> {
    // param 0: a (i64), param 1: b (i64) -> i64
    // locals: 2: node (i32), 3: cur (i64), 4: acc (i64), 5: cnt (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I64);

    // if b >= a: cnt = b - a + 1; check heap_limit + fuel before allocating anything
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 0);
    b.push(0x59); // i64.ge_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    push_local_get(&mut b, 1);
    push_local_get(&mut b, 0);
    b.push(0x7D); // b - a
    push_i64_const(&mut b, 1);
    b.push(0x7C); // + 1
    push_local_set(&mut b, 5);

    // Check heap_limit: (heap_ptr - heap_base) + cnt * 40 + 24 > heap_limit => err = 4
    push_global_get(&mut b, GL_HEAP_LIMIT);
    push_i64_const(&mut b, 0);
    b.push(0x55);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_global_get(&mut b, GL_HEAP_PTR);
    push_global_get(&mut b, GL_HEAP_BASE);
    b.push(0x6B);
    b.push(0xAD); // u32->u64
    push_local_get(&mut b, 5);
    push_i64_const(&mut b, 40);
    b.push(0x7E);
    b.push(0x7C);
    push_i64_const(&mut b, 24);
    b.push(0x7C);
    push_global_get(&mut b, GL_HEAP_LIMIT);
    b.push(0x56); // gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_HEAP_LIMIT);
    push_global_set(&mut b, GL_ERROR);
    b.push(0x00);
    b.push(0x0B);
    b.push(0x0B);

    // Charge list creation steps upfront
    push_local_get(&mut b, 5);
    push_call(&mut b, consume_fn);
    b.push(0x0B);

    // acc = Nil
    push_i32_const(&mut b, 16);
    push_call(&mut b, alloc_fn);
    push_local_tee(&mut b, 2);
    push_i32_const(&mut b, 1);
    push_store_i32(&mut b, 0);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 0);
    push_store_i32(&mut b, 4);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 0);
    push_store_i32(&mut b, 8);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 0);
    push_store_i32(&mut b, 12);
    push_local_get(&mut b, 2);
    b.push(0xAD);
    push_local_set(&mut b, 4);

    // cur = b
    push_local_get(&mut b, 1);
    push_local_set(&mut b, 3);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 3);
    push_local_get(&mut b, 0);
    b.push(0x53); // cur < a
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_i32_const(&mut b, 32);
    push_call(&mut b, alloc_fn);
    push_local_tee(&mut b, 2);
    push_i32_const(&mut b, 1);
    push_store_i32(&mut b, 0);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 1); // Cons tag
    push_store_i32(&mut b, 4);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 2); // arity
    push_store_i32(&mut b, 8);
    // ptr_mask = 0b10
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 2);
    push_store_i32(&mut b, 12);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 3);
    push_store_i64(&mut b, 16);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 4);
    push_store_i64(&mut b, 24);
    push_local_get(&mut b, 2);
    b.push(0xAD);
    push_local_set(&mut b, 4);

    push_local_get(&mut b, 3);
    push_i64_const(&mut b, 1);
    b.push(0x7D);
    push_local_set(&mut b, 3);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    push_local_get(&mut b, 4);
    b.push(0x0B);
    b
}

const FREELIST_BIN_SIZES: [i32; 8] = [16, 24, 32, 48, 64, 96, 128, 256];

/// Fails the allocation when the condition on the stack holds.
fn push_fail_if(b: &mut Vec<u8>, metering_active: bool) {
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if metering_active {
        push_i32_const(b, ERR_HEAP_LIMIT);
        push_global_set(b, GL_ERROR);
    }
    b.push(0x00); // unreachable
    b.push(0x0B);
}

/// Allocates a heap block from an 8-size-class freelist or bumps `$heap_ptr` (with optional metering/heap-limit checks).
pub(crate) fn build_rt_alloc_impl(
    metering_active: bool,
    freelist_base: i32,
    gl_heap_in_use: Option<u32>,
) -> Vec<u8> {
    // param 0: size (i32) -> ptr (i32)
    // locals: 1: cur (i32), 2: next/zero_off (i32), 3: needed_pages (i32),
    //         4: payload (i32), 5: bin_tag (i32), 6: slot_addr/chunk_size (i32), 7: cost (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // Refuse a size of 2 GiB or more and compute 8-byte aligned payload.
    push_local_get(&mut b, 0);
    push_i32_const(&mut b, 0);
    b.push(0x48); // i32.lt_s
    push_fail_if(&mut b, metering_active);

    push_local_get(&mut b, 0);
    push_i32_const(&mut b, 7);
    b.push(0x6A);
    push_i32_const(&mut b, -8);
    b.push(0x71);
    push_local_set(&mut b, 4);

    if metering_active {
        // Deduct allocation fuel from aligned = payload + 8 before freelist lookup.
        push_local_get(&mut b, 4);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
        push_i32_const(&mut b, 3);
        b.push(0x76); // i32.shr_u
        b.push(0xAD); // i64.extend_i32_u
        push_local_tee(&mut b, 7);
        push_i64_const(&mut b, 1);
        b.push(0x53); // i64.lt_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i64_const(&mut b, 1);
        push_local_set(&mut b, 7);
        b.push(0x0B);

        push_global_get(&mut b, GL_FUEL);
        push_local_get(&mut b, 7);
        b.push(0x53); // fuel < cost
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, ERR_STEP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
        b.push(0x00); // unreachable
        b.push(0x0B);

        push_global_get(&mut b, GL_FUEL);
        push_local_get(&mut b, 7);
        b.push(0x7D);
        push_global_set(&mut b, GL_FUEL);
    }

    // Map payload into one of 8 size classes (minimum 16B) or bin_tag = -1 for > 256B.
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    for (idx, &sz) in FREELIST_BIN_SIZES.iter().enumerate() {
        push_local_get(&mut b, 4);
        push_i32_const(&mut b, sz);
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, idx as i32);
        push_local_set(&mut b, 5);
        push_i32_const(&mut b, sz);
        push_local_set(&mut b, 4);
        b.push(0x0C);
        write_u32_leb(&mut b, 1);
        b.push(0x0B);
    }
    push_i32_const(&mut b, -1);
    push_local_set(&mut b, 5);
    b.push(0x0B);

    // Try freelist pop + MVP zero-init loop when bin_tag <u 8.
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, freelist_base);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A);
    push_local_tee(&mut b, 6); // slot_addr
    push_load_i32(&mut b, 0);
    push_local_tee(&mut b, 1); // cur = head
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 6);
    push_local_get(&mut b, 1);
    push_load_i32(&mut b, 8); // next_free = [head + 8]
    push_store_i32(&mut b, 0);

    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 2);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 4);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    b.push(0x6A);
    push_i64_const(&mut b, 0);
    push_store_i64(&mut b, 0);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 8);
    b.push(0x6A);
    push_local_set(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B);
    b.push(0x0B);

    if let Some(g) = gl_heap_in_use {
        push_global_get(&mut b, g);
        push_local_get(&mut b, 4);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x7C); // i64.add
        push_global_set(&mut b, g);
    }

    push_local_get(&mut b, 1);
    b.push(0x0F); // return head
    b.push(0x0B);
    b.push(0x0B);

    // Bump allocation: chunk_size = payload + 8 (or +16 for >256B when tracking heap_in_use).
    push_local_get(&mut b, 4);
    if gl_heap_in_use.is_some() {
        push_local_get(&mut b, 5);
        push_i32_const(&mut b, 8);
        b.push(0x49); // i32.lt_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        push_i32_const(&mut b, 8);
        b.push(0x05);
        push_i32_const(&mut b, 16);
        b.push(0x0B);
    } else {
        push_i32_const(&mut b, 8);
    }
    b.push(0x6A);
    push_local_set(&mut b, 6);

    push_global_get(&mut b, GL_HEAP_PTR);
    push_local_tee(&mut b, 1);
    push_local_get(&mut b, 6);
    b.push(0x6A);
    push_local_set(&mut b, 2);

    // The end of the block, rounded up to a page, wraps around near 4 GiB.
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 65535);
    b.push(0x6A);
    push_local_get(&mut b, 1);
    b.push(0x49); // i32.lt_u
    push_fail_if(&mut b, metering_active);

    if metering_active {
        // if heap_limit > 0 && (next - heap_base) as u64 > heap_limit -> HeapLimitExceeded
        push_global_get(&mut b, GL_HEAP_LIMIT);
        push_i64_const(&mut b, 0);
        b.push(0x55); // i64.gt_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_local_get(&mut b, 2);
        push_global_get(&mut b, GL_HEAP_BASE);
        b.push(0x6B); // i32.sub
        b.push(0xAD); // i64.extend_i32_u
        push_global_get(&mut b, GL_HEAP_LIMIT);
        b.push(0x56); // i64.gt_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, ERR_HEAP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
        b.push(0x00);
        b.push(0x0B);
        b.push(0x0B);
    }

    // needed_pages = (next + 65535) >> 16
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 65535);
    b.push(0x6A);
    push_i32_const(&mut b, 16);
    b.push(0x76);
    push_local_tee(&mut b, 3);

    b.push(0x3F);
    b.push(0x00); // memory.size
    b.push(0x4B); // i32.gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 3);
    b.push(0x3F);
    b.push(0x00);
    b.push(0x6B);
    push_local_set(&mut b, 3);
    push_grow_memory(&mut b, 3);
    if metering_active {
        push_i32_const(&mut b, ERR_HEAP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
    }
    b.push(0x00);
    b.push(0x0B);
    b.push(0x0B);

    push_local_get(&mut b, 2);
    push_global_set(&mut b, GL_HEAP_PTR);

    if let Some(g) = gl_heap_in_use {
        push_global_get(&mut b, g);
        push_local_get(&mut b, 4);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x7C); // i64.add
        push_global_set(&mut b, g);

        push_local_get(&mut b, 5);
        push_i32_const(&mut b, 8);
        b.push(0x49); // i32.lt_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        // bin_tag < 8: 8-byte prefix [cur] = (0x4D49_4D4F << 32) | bin_tag, return cur + 8
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_0000_0000_u64 as i64);
        push_local_get(&mut b, 5);
        b.push(0xAD);
        b.push(0x84);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
        b.push(0x05);
        // bin_tag == -1: 16-byte prefix [cur+0] = payload, [cur+8] = (0x4D49_4D4F << 32) | 0xFFFF_FFFF, return cur + 16
        push_local_get(&mut b, 1);
        push_local_get(&mut b, 4);
        b.push(0xAD);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_FFFF_FFFF_u64 as i64);
        push_store_i64(&mut b, 8);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 16);
        b.push(0x6A);
        b.push(0x0B);
    } else {
        // Store unified 8-byte prefix [cur] = (0x4D49_4D4F << 32) | (bin_tag as u32) and return cur + 8.
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_0000_0000_u64 as i64);
        push_local_get(&mut b, 5);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x84); // i64.or
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
    }
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_alloc_checked(
    metering_active: bool,
    freelist_base: i32,
    gl_heap_in_use: Option<u32>,
) -> Vec<u8> {
    build_rt_alloc_impl(metering_active, freelist_base, gl_heap_in_use)
}

pub(crate) fn build_rt_reset_heap(
    heap_init: i32,
    freelist_base: i32,
    has_metering_globals: bool,
    gl_heap_in_use: Option<u32>,
    cont_globals: Option<(u32, u32, u32, u32, u32)>,
) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_i32_const(&mut b, heap_init);
    push_global_set(&mut b, GL_HEAP_PTR);
    for off in [0u32, 8, 16, 24] {
        push_i32_const(&mut b, freelist_base);
        push_i64_const(&mut b, 0);
        push_store_i64(&mut b, off);
    }
    if has_metering_globals {
        push_i32_const(&mut b, 0);
        push_global_set(&mut b, GL_ERROR);
        push_i32_const(&mut b, 0);
        push_global_set(&mut b, GL_DEPTH);
    }
    if let Some(g) = gl_heap_in_use {
        push_i64_const(&mut b, 0);
        push_global_set(&mut b, g);
    }
    if let Some((gl_yc, gl_yt, gl_ch, gl_cl, gl_cf)) = cont_globals {
        push_i64_const(&mut b, 0);
        push_global_set(&mut b, gl_yc);
        push_i64_const(&mut b, 0);
        push_global_set(&mut b, gl_yt);
        push_i32_const(&mut b, 0);
        push_global_set(&mut b, gl_ch);
        push_i32_const(&mut b, 0);
        push_global_set(&mut b, gl_cl);
        push_i32_const(&mut b, 0);
        push_global_set(&mut b, gl_cf);
    }
    b.push(0x0B);
    b
}

/// Globals the wrapper of an exported library function uses (ADR 0193).
pub(crate) struct LibExitGlobals {
    pub depth: u32,
    pub exc_active: u32,
    pub exc_val: u32,
    pub error: u32,
}

/// Wrapper of an exported library function (ADR 0193): counts `$lib_call_depth` around the
/// call to `body_fn` and, when the outermost call leaves with `$exc_active` set, drops
/// `$exc_val`, clears both, writes `9` to `$error` when it is `0`, and returns `0`.
pub(crate) fn build_lib_exit_wrapper(
    nparams: u32,
    body_fn: u32,
    drop_fn: u32,
    g: &LibExitGlobals,
) -> Vec<u8> {
    let mut b = Vec::new();
    let res = nparams;
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    push_global_get(&mut b, g.depth);
    push_i32_const(&mut b, 1);
    b.push(0x6A); // i32.add
    push_global_set(&mut b, g.depth);
    for i in 0..nparams {
        push_local_get(&mut b, i);
    }
    push_call(&mut b, body_fn);
    push_local_set(&mut b, res);
    push_global_get(&mut b, g.depth);
    push_i32_const(&mut b, 1);
    b.push(0x6B); // i32.sub
    push_global_set(&mut b, g.depth);
    push_global_get(&mut b, g.depth);
    b.push(0x45); // i32.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_global_get(&mut b, g.exc_active);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_global_get(&mut b, g.exc_val);
    push_call(&mut b, drop_fn);
    push_i64_const(&mut b, 0);
    push_global_set(&mut b, g.exc_val);
    push_i32_const(&mut b, 0);
    push_global_set(&mut b, g.exc_active);
    push_global_get(&mut b, g.error);
    b.push(0x45); // i32.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_UNCAUGHT_EXCEPTION);
    push_global_set(&mut b, g.error);
    b.push(0x0B);
    push_i64_const(&mut b, 0);
    push_local_set(&mut b, res);
    b.push(0x0B);
    b.push(0x0B);
    push_local_get(&mut b, res);
    b.push(0x0B);
    b
}

/// Instructions `__mimoid_reset_heap` appends to clear the exception globals (ADR 0193).
pub(crate) fn exc_reset_instrs(gl_exc_active: u32, gl_exc_val: u32) -> Vec<u8> {
    let mut b = Vec::new();
    push_i32_const(&mut b, 0);
    push_global_set(&mut b, gl_exc_active);
    push_i64_const(&mut b, 0);
    push_global_set(&mut b, gl_exc_val);
    b
}

pub(crate) fn build_rt_heap_in_use(gl_heap_in_use: u32) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_global_get(&mut b, gl_heap_in_use);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_heap_in_use_mt(mt_meta_base: i32) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_i32_const(&mut b, mt_meta_base + 12);
    push_atomic_load_i32(&mut b, 0);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x0B);
    b
}

/// Multi-threaded allocator using shared-memory atomic bump pointer and spinlock-guarded freelist.
pub(crate) fn build_rt_alloc_mt(
    metering_active: bool,
    freelist_base: i32,
    mt_meta_base: i32,
    heap_init: i32,
    track_heap_in_use: bool,
) -> Vec<u8> {
    // param 0: size (i32) -> ptr (i32)
    // locals: 1: cur (i32), 2: next/zero_off (i32), 3: needed_pages (i32),
    //         4: payload (i32), 5: bin_tag (i32), 6: slot_addr/chunk_size (i32), 7: cost (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // Refuse a size of 2 GiB or more and compute 8-byte aligned payload.
    push_local_get(&mut b, 0);
    push_i32_const(&mut b, 0);
    b.push(0x48); // i32.lt_s
    push_fail_if(&mut b, metering_active);

    push_local_get(&mut b, 0);
    push_i32_const(&mut b, 7);
    b.push(0x6A);
    push_i32_const(&mut b, -8);
    b.push(0x71);
    push_local_set(&mut b, 4);

    if metering_active {
        push_local_get(&mut b, 4);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
        push_i32_const(&mut b, 3);
        b.push(0x76);
        b.push(0xAD);
        push_local_tee(&mut b, 7);
        push_i64_const(&mut b, 1);
        b.push(0x53);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i64_const(&mut b, 1);
        push_local_set(&mut b, 7);
        b.push(0x0B);

        push_global_get(&mut b, GL_FUEL);
        push_local_get(&mut b, 7);
        b.push(0x53);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, ERR_STEP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
        b.push(0x00);
        b.push(0x0B);

        push_global_get(&mut b, GL_FUEL);
        push_local_get(&mut b, 7);
        b.push(0x7D);
        push_global_set(&mut b, GL_FUEL);
    }

    // Map payload into one of 8 size classes or bin_tag = -1.
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    for (idx, &sz) in FREELIST_BIN_SIZES.iter().enumerate() {
        push_local_get(&mut b, 4);
        push_i32_const(&mut b, sz);
        b.push(0x4D);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, idx as i32);
        push_local_set(&mut b, 5);
        push_i32_const(&mut b, sz);
        push_local_set(&mut b, 4);
        b.push(0x0C);
        write_u32_leb(&mut b, 1);
        b.push(0x0B);
    }
    push_i32_const(&mut b, -1);
    push_local_set(&mut b, 5);
    b.push(0x0B);

    // Lazily initialize shared_heap_ptr at mt_meta_base + 0 to heap_init if 0.
    push_i32_const(&mut b, mt_meta_base);
    push_atomic_load_i32(&mut b, 0);
    b.push(0x45); // i32.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, mt_meta_base);
    push_i32_const(&mut b, 0);
    push_i32_const(&mut b, heap_init);
    push_atomic_rmw_cmpxchg_i32(&mut b, 0);
    b.push(0x1A); // drop
    b.push(0x0B);

    // Try freelist pop under spinlock (mt_meta_base + 4) when bin_tag <u 8.
    let lock_addr = mt_meta_base + 4;
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 8);
    b.push(0x49);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    emit_wasm_spin_lock(&mut b, lock_addr);
    push_i32_const(&mut b, freelist_base);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_local_tee(&mut b, 6);
    push_load_i32(&mut b, 0);
    push_local_tee(&mut b, 1);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 6);
    push_local_get(&mut b, 1);
    push_load_i32(&mut b, 8);
    push_store_i32(&mut b, 0);
    emit_wasm_spin_unlock(&mut b, lock_addr);

    // Zero-init popped block
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 2);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 4);
    b.push(0x49);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    b.push(0x6A);
    push_i64_const(&mut b, 0);
    push_store_i64(&mut b, 0);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 8);
    b.push(0x6A);
    push_local_set(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B);
    b.push(0x0B);

    if track_heap_in_use {
        push_i32_const(&mut b, mt_meta_base + 12);
        push_local_get(&mut b, 4);
        push_atomic_rmw_add_i32(&mut b, 0);
        b.push(0x1A); // drop
    }
    push_local_get(&mut b, 1);
    b.push(0x0F); // return
    b.push(0x05); // else: empty freelist -> unlock
    emit_wasm_spin_unlock(&mut b, lock_addr);
    b.push(0x0B);
    b.push(0x0B);

    // Bump allocation: chunk_size = payload + (8 or 16)
    push_local_get(&mut b, 4);
    if track_heap_in_use {
        push_local_get(&mut b, 5);
        push_i32_const(&mut b, 8);
        b.push(0x49);
        b.push(0x04);
        b.push(VALTYPE_I32);
        push_i32_const(&mut b, 8);
        b.push(0x05);
        push_i32_const(&mut b, 16);
        b.push(0x0B);
    } else {
        push_i32_const(&mut b, 8);
    }
    b.push(0x6A);
    push_local_set(&mut b, 6);

    // Move the shared heap pointer from cur to next = cur + chunk_size. A failure leaves it alone,
    // so that it never wraps around.
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, mt_meta_base);
    push_atomic_load_i32(&mut b, 0);
    push_local_tee(&mut b, 1);
    push_local_get(&mut b, 6);
    b.push(0x6A);
    push_local_set(&mut b, 2);

    // The end of the block, rounded up to a page, wraps around near 4 GiB.
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 65535);
    b.push(0x6A);
    push_local_get(&mut b, 1);
    b.push(0x49); // i32.lt_u
    push_fail_if(&mut b, metering_active);

    push_i32_const(&mut b, mt_meta_base);
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    push_atomic_rmw_cmpxchg_i32(&mut b, 0);
    push_local_get(&mut b, 1);
    b.push(0x47); // i32.ne
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    if metering_active {
        push_global_get(&mut b, GL_HEAP_LIMIT);
        push_i64_const(&mut b, 0);
        b.push(0x55);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_local_get(&mut b, 2);
        push_global_get(&mut b, GL_HEAP_BASE);
        b.push(0x6B);
        b.push(0xAD);
        push_global_get(&mut b, GL_HEAP_LIMIT);
        b.push(0x56);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, ERR_HEAP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
        b.push(0x00);
        b.push(0x0B);
        b.push(0x0B);
    }

    // needed_pages = (next + 65535) >> 16; grow under spinlock if needed
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 65535);
    b.push(0x6A);
    push_i32_const(&mut b, 16);
    b.push(0x76);
    push_local_tee(&mut b, 3);
    b.push(0x3F);
    b.push(0x00);
    b.push(0x4B);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    emit_wasm_spin_lock(&mut b, lock_addr);
    push_local_get(&mut b, 3);
    b.push(0x3F);
    b.push(0x00);
    b.push(0x4B);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 3);
    b.push(0x3F);
    b.push(0x00);
    b.push(0x6B);
    push_local_set(&mut b, 3);
    push_grow_memory(&mut b, 3);
    emit_wasm_spin_unlock(&mut b, lock_addr);
    if metering_active {
        push_i32_const(&mut b, ERR_HEAP_LIMIT);
        push_global_set(&mut b, GL_ERROR);
    }
    b.push(0x00);
    b.push(0x0B);
    b.push(0x0B);
    emit_wasm_spin_unlock(&mut b, lock_addr);
    b.push(0x0B);

    // Zero-init newly bumped payload [cur + 8 .. next]
    push_i32_const(&mut b, 8);
    push_local_set(&mut b, 2);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 6);
    b.push(0x49);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    b.push(0x6A);
    push_i64_const(&mut b, 0);
    push_store_i64(&mut b, 0);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 8);
    b.push(0x6A);
    push_local_set(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B);
    b.push(0x0B);

    // Write prefix matching build_rt_alloc_impl and return payload pointer.
    if track_heap_in_use {
        push_i32_const(&mut b, mt_meta_base + 12);
        push_local_get(&mut b, 4);
        push_atomic_rmw_add_i32(&mut b, 0);
        b.push(0x1A); // drop

        push_local_get(&mut b, 5);
        push_i32_const(&mut b, 8);
        b.push(0x49); // i32.lt_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_0000_0000_u64 as i64);
        push_local_get(&mut b, 5);
        b.push(0xAD);
        b.push(0x84);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
        b.push(0x05);
        push_local_get(&mut b, 1);
        push_local_get(&mut b, 4);
        b.push(0xAD);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_FFFF_FFFF_u64 as i64);
        push_store_i64(&mut b, 8);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 16);
        b.push(0x6A);
        b.push(0x0B);
    } else {
        push_local_get(&mut b, 1);
        push_i64_const(&mut b, 0x4D49_4D4F_0000_0000_u64 as i64);
        push_local_get(&mut b, 5);
        b.push(0xAD);
        b.push(0x84);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 1);
        push_i32_const(&mut b, 8);
        b.push(0x6A);
    }
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_set_limits() -> Vec<u8> {
    // params: (step_limit: i64, depth_limit: i32, heap_limit: i64) -> ()
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_local_get(&mut b, 0);
    push_global_set(&mut b, GL_FUEL);
    push_i32_const(&mut b, 0);
    push_global_set(&mut b, GL_DEPTH);
    push_local_get(&mut b, 1);
    push_global_set(&mut b, GL_DEPTH_LIMIT);
    push_local_get(&mut b, 2);
    push_global_set(&mut b, GL_HEAP_LIMIT);
    push_i32_const(&mut b, 0);
    push_global_set(&mut b, GL_ERROR);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_remaining_fuel() -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_global_get(&mut b, GL_FUEL);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_last_error() -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_global_get(&mut b, GL_ERROR);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_consume_fuel() -> Vec<u8> {
    // param 0: cost (i64) -> ()
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    // Negative host cost triggers HostEffectError
    push_local_get(&mut b, 0);
    push_i64_const(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_HOST_EFFECT);
    push_global_set(&mut b, GL_ERROR);
    b.push(0x00);
    b.push(0x0B);

    push_global_get(&mut b, GL_FUEL);
    push_local_get(&mut b, 0);
    b.push(0x7D); // i64.sub
    push_global_set(&mut b, GL_FUEL);

    push_global_get(&mut b, GL_FUEL);
    push_i64_const(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_STEP_LIMIT);
    push_global_set(&mut b, GL_ERROR);
    b.push(0x00);
    b.push(0x0B);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_enter_call(consume_fn: u32) -> Vec<u8> {
    // param 0: cost (i64) -> ()
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_local_get(&mut b, 0);
    push_call(&mut b, consume_fn);

    push_global_get(&mut b, GL_DEPTH);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_global_set(&mut b, GL_DEPTH);

    push_global_get(&mut b, GL_DEPTH_LIMIT);
    push_i32_const(&mut b, 0);
    b.push(0x4A); // i32.gt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_global_get(&mut b, GL_DEPTH);
    push_global_get(&mut b, GL_DEPTH_LIMIT);
    b.push(0x4A); // depth > limit
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_DEPTH_LIMIT);
    push_global_set(&mut b, GL_ERROR);
    b.push(0x00);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_exit_call() -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_global_get(&mut b, GL_DEPTH);
    push_i32_const(&mut b, 1);
    b.push(0x6B);
    push_global_set(&mut b, GL_DEPTH);
    b.push(0x0B);
    b
}

pub(crate) fn build_rt_box_opaque(alloc_fn: u32) -> Vec<u8> {
    // param 0: type_id (i32), param 1: handle (i64) -> boxed ptr (i64)
    // local 2: ptr (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);

    push_i32_const(&mut b, 24);
    push_call(&mut b, alloc_fn);
    push_local_tee(&mut b, 2);

    push_i32_const(&mut b, 1); // rc = 1
    push_store_i32(&mut b, 0);

    push_local_get(&mut b, 2);
    push_i32_const(&mut b, TAG_HOST_OPAQUE as i32);
    push_store_i32(&mut b, 4);

    push_local_get(&mut b, 2);
    push_local_get(&mut b, 0); // type_id
    push_store_i32(&mut b, 8);

    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 0); // ptr_mask = 0
    push_store_i32(&mut b, 12);

    push_local_get(&mut b, 2);
    push_local_get(&mut b, 1); // handle
    push_store_i64(&mut b, 16);

    push_local_get(&mut b, 2);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x0B);
    b
}

/// Decodes a `SmallInt` (LSB=1 immediate `(n<<1)|1` or LSB=0 `TAG_BIGINT` heap node) into `dst_addr`.
/// Returns header `(word_len | (neg << 31))` as `i32`.
pub(crate) fn build_rt_exact_unpack() -> Vec<u8> {
    // param 0: val (i64), param 1: dst_addr (i32) -> hdr (i32)
    // local 2: signed_val (i64), local 3: hdr (i32), local 4: len (i32), local 5: idx (i32), local 6: ptr (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);

    // Check (val & 1) != 0 => SmallInt immediate
    push_local_get(&mut b, 0);
    push_i64_const(&mut b, 1);
    b.push(0x83); // i64.and
    push_i64_const(&mut b, 0);
    b.push(0x52); // != 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    push_local_get(&mut b, 0);
    push_i64_const(&mut b, 1);
    b.push(0x87); // i64.shr_s
    push_local_tee(&mut b, 2);
    push_i64_const(&mut b, 0);
    b.push(0x51); // == 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, 0);
    b.push(0x0F); // return 0
    b.push(0x0B);

    push_local_get(&mut b, 2);
    push_i64_const(&mut b, 0);
    b.push(0x53); // < 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // negative immediate: store (-n) and return 1 | 0x8000_0000
    push_local_get(&mut b, 1);
    push_i64_const(&mut b, 0);
    push_local_get(&mut b, 2);
    b.push(0x7D);
    push_store_i64(&mut b, 0);
    push_i32_const(&mut b, (1u32 | 0x8000_0000) as i32);
    b.push(0x0F);
    b.push(0x0B);

    // positive immediate
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    push_store_i64(&mut b, 0);
    push_i32_const(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    // Heap pointer: ptr = i32.wrap(val)
    push_local_get(&mut b, 0);
    b.push(0xA7);
    push_local_tee(&mut b, 6);
    push_load_i32(&mut b, 8); // hdr = len | (neg << 31)
    push_local_tee(&mut b, 3);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_local_set(&mut b, 4);

    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 5);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 5);
    push_local_get(&mut b, 4);
    b.push(0x4E); // i32.ge_u
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // dst[idx*8] = ptr[16 + idx*8]
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 6);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 16);
    push_store_i64(&mut b, 0);

    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 5);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    push_local_get(&mut b, 3);
    b.push(0x0B);
    b
}

/// Normalizes limbs in `src_addr` (`len`, `neg`) and packs into SmallInt immediate or `TAG_BIGINT`.
pub(crate) fn build_rt_exact_pack(alloc_fn: u32, runtime_fail_fn: u32) -> Vec<u8> {
    // params: (src_addr: i32, len: i32, neg: i32) -> i64
    // locals: 3: w0 (i64), 4: ptr (i32), 5: idx (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);

    // Strip high zero words
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 0);
    b.push(0x4C); // len <= 0
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_local_get(&mut b, 0);
    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 1);
    b.push(0x6B);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_i64_const(&mut b, 0);
    b.push(0x52); // != 0
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 1);
    b.push(0x6B);
    push_local_set(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // len == 0 -> immediate 0 = 1i64
    push_local_get(&mut b, 1);
    b.push(0x45); // eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i64_const(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    // len > 64 => NumericOverflow (6)
    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 64);
    b.push(0x4A); // i32.gt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, ERR_NUMERIC_OVERFLOW);
    push_call(&mut b, runtime_fail_fn);
    b.push(0x00);
    b.push(0x0B);

    // If len == 1 check 63-bit SmallInt bounds
    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 1);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 0);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 3);
    push_local_get(&mut b, 2); // neg
    b.push(0x45); // !neg
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 3);
    push_i64_const(&mut b, 0x3FFF_FFFF_FFFF_FFFFu64 as i64);
    b.push(0x58); // le_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 3);
    push_i64_const(&mut b, 1);
    b.push(0x86); // i64.shl
    push_i64_const(&mut b, 1);
    b.push(0x84);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x05); // else neg
    push_local_get(&mut b, 3);
    push_i64_const(&mut b, 0x4000_0000_0000_0000u64 as i64);
    b.push(0x58); // le_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i64_const(&mut b, 0);
    push_local_get(&mut b, 3);
    b.push(0x7D);
    push_i64_const(&mut b, 1);
    b.push(0x86); // i64.shl
    push_i64_const(&mut b, 1);
    b.push(0x84);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    // Allocate 16 + len * 8 bytes
    push_i32_const(&mut b, 16);
    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_call(&mut b, alloc_fn);
    push_local_tee(&mut b, 4);
    push_i32_const(&mut b, 1); // rc = 1
    push_store_i32(&mut b, 0);

    push_local_get(&mut b, 4);
    push_i32_const(&mut b, TAG_BIGINT as i32);
    push_store_i32(&mut b, 4);

    // [ptr+8] = len | (neg << 31)
    push_local_get(&mut b, 4);
    push_local_get(&mut b, 1);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 31);
    b.push(0x74);
    b.push(0x72); // i32.or
    push_store_i32(&mut b, 8);

    // [ptr+12] = ptr_mask = 0
    push_local_get(&mut b, 4);
    push_i32_const(&mut b, 0);
    push_store_i32(&mut b, 12);

    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 5);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 5);
    push_local_get(&mut b, 1);
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_local_get(&mut b, 4);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 0);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_store_i64(&mut b, 16);

    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 5);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    push_local_get(&mut b, 4);
    b.push(0xAD);
    b.push(0x0B);
    b
}

/// Compares magnitudes in `lhs_addr` (`len_a`) and `rhs_addr` (`len_b`), returning `-1`, `0`, or `1` (`i32`).
pub(crate) fn build_rt_cmp_mag() -> Vec<u8> {
    // params: 0: addr_a (i32), 1: len_a (i32), 2: addr_b (i32), 3: len_b (i32) -> i32
    // locals: 4: idx (i32), 5: wa (i64), 6: wb (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    push_local_get(&mut b, 1);
    push_local_get(&mut b, 3);
    b.push(0x49); // lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, -1);
    b.push(0x0F);
    b.push(0x0B);

    push_local_get(&mut b, 1);
    push_local_get(&mut b, 3);
    b.push(0x4B); // gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    push_local_get(&mut b, 1);
    push_local_set(&mut b, 4);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_local_get(&mut b, 4);
    push_i32_const(&mut b, 1);
    b.push(0x6B);
    push_local_set(&mut b, 4);

    push_local_get(&mut b, 0);
    push_local_get(&mut b, 4);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 5);

    push_local_get(&mut b, 2);
    push_local_get(&mut b, 4);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 6);

    push_local_get(&mut b, 5);
    push_local_get(&mut b, 6);
    b.push(0x54); // lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, -1);
    b.push(0x0F);
    b.push(0x0B);

    push_local_get(&mut b, 5);
    push_local_get(&mut b, 6);
    b.push(0x56); // gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    push_i32_const(&mut b, 0);
    b.push(0x0B);
    b
}

/// Signed comparison `(lhs: i64, rhs: i64) -> i64 (-1 | 0 | 1)`.
pub(crate) fn build_rt_exact_cmp(unpack_fn: u32, cmp_mag_fn: u32) -> Vec<u8> {
    // locals: 2: ha, 3: hb, 4: na, 5: nb, 6: c (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 5);
    b.push(VALTYPE_I32);

    push_local_get(&mut b, 0);
    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_call(&mut b, unpack_fn);
    push_local_tee(&mut b, 2);
    push_i32_const(&mut b, 31);
    b.push(0x76);
    push_local_set(&mut b, 4);

    push_local_get(&mut b, 1);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_call(&mut b, unpack_fn);
    push_local_tee(&mut b, 3);
    push_i32_const(&mut b, 31);
    b.push(0x76);
    push_local_set(&mut b, 5);

    push_local_get(&mut b, 4);
    push_local_get(&mut b, 5);
    b.push(0x47); // na != nb
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 4);
    b.push(0x04);
    b.push(0x7E); // i64
    push_i64_const(&mut b, -1);
    b.push(0x05);
    push_i64_const(&mut b, 1);
    b.push(0x0B);
    b.push(0x0F);
    b.push(0x0B);

    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_local_get(&mut b, 3);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_call(&mut b, cmp_mag_fn);
    push_local_set(&mut b, 6);

    push_local_get(&mut b, 4);
    b.push(0x04);
    b.push(0x7E);
    push_i64_const(&mut b, 0);
    push_local_get(&mut b, 6);
    b.push(0xAC);
    b.push(0x7D);
    b.push(0x05);
    push_local_get(&mut b, 6);
    b.push(0xAC);
    b.push(0x0B);
    b.push(0x0B);
    b
}

/// Exact integer `neg(x)` (`SmallInt` immediate or heap `TAG_BIGINT`).
pub(crate) fn build_rt_exact_neg(unpack_fn: u32, pack_fn: u32) -> Vec<u8> {
    // param 0: x (i64) -> i64
    // locals: 1: hdr, 2: len, 3: neg
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    push_local_get(&mut b, 0);
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_call(&mut b, unpack_fn);
    push_local_tee(&mut b, 1);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_local_set(&mut b, 2);

    push_local_get(&mut b, 1);
    push_i32_const(&mut b, 31);
    b.push(0x76);
    push_i32_const(&mut b, 1);
    b.push(0x73); // flip sign
    push_local_set(&mut b, 3);

    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 2);
    push_local_get(&mut b, 3);
    push_call(&mut b, pack_fn);
    b.push(0x0B);
    b
}

/// Exact arbitrary-precision `add`/`sub`/`mul`: `op: 0=add, 1=sub, 2=mul`.
pub(crate) fn build_rt_exact_arith(unpack_fn: u32, pack_fn: u32, cmp_mag_fn: u32) -> Vec<u8> {
    // params: 0: lhs (i64), 1: rhs (i64), 2: op (i32) -> i64
    // locals:
    //   3: ha(i32), 4: hb(i32), 5: la(i32), 6: lb(i32), 7: na(i32), 8: nb(i32),
    //   9: i(i32), 10: j(i32), 11: maxl(i32), 12: res_neg(i32), 13: swap(i32)
    //   14: wa(i64), 15: wb(i64), 16: sum(i64), 17: carry(i64), 18: cnext(i64), 19: borrow(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 11);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I64);

    push_local_get(&mut b, 0);
    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_call(&mut b, unpack_fn);
    push_local_tee(&mut b, 3);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_local_set(&mut b, 5);
    push_local_get(&mut b, 3);
    push_i32_const(&mut b, 31);
    b.push(0x76);
    push_local_set(&mut b, 7);

    push_local_get(&mut b, 1);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_call(&mut b, unpack_fn);
    push_local_tee(&mut b, 4);
    push_i32_const(&mut b, 0xFF);
    b.push(0x71);
    push_local_set(&mut b, 6);
    push_local_get(&mut b, 4);
    push_i32_const(&mut b, 31);
    b.push(0x76);
    push_local_set(&mut b, 8);

    // If op == 1 (sub), flip nb if lb > 0
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 1);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 6);
    push_i32_const(&mut b, 0);
    b.push(0x4A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 8);
    push_i32_const(&mut b, 1);
    b.push(0x73);
    push_local_set(&mut b, 8);
    b.push(0x0B);
    b.push(0x0B);

    // Branch: if op == 2 => multiply (32-bit half-limbs)
    push_local_get(&mut b, 2);
    push_i32_const(&mut b, 2);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    // Zero SCRATCH_OUT[0 .. (la + lb + 1) * 8]
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 9);
    push_local_get(&mut b, 5);
    push_local_get(&mut b, 6);
    b.push(0x6A);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 11);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 11);
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_i64_const(&mut b, 0);
    push_store_i64(&mut b, 0);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 9);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // Half-limb multiply: 2*la by 2*lb u32 words stored into u32 slots at SCRATCH_OUT_ADDR
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 9);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, 1);
    b.push(0x74); // la * 2
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_i64_const(&mut b, 0);
    push_local_set(&mut b, 17); // carry = 0
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 10);
    // Inner loop j < 2 * lb
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 10);
    push_local_get(&mut b, 6);
    push_i32_const(&mut b, 1);
    b.push(0x74);
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // cur = out_u32[i+j] + lhs_u32[i] * rhs_u32[j] + carry
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 10);
    b.push(0x6A);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_load_i32(&mut b, 0);
    b.push(0xAD); // u32 -> u64

    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_load_i32(&mut b, 0);
    b.push(0xAD);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_local_get(&mut b, 10);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_load_i32(&mut b, 0);
    b.push(0xAD);
    b.push(0x7E); // mul u64
    b.push(0x7C); // + out_u32[i+j]
    push_local_get(&mut b, 17);
    b.push(0x7C); // + carry
    push_local_set(&mut b, 16);

    // out_u32[i+j] = cur & 0xffff_ffff
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 10);
    b.push(0x6A);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 16);
    b.push(0xA7);
    push_store_i32(&mut b, 0);

    // carry = cur >> 32
    push_local_get(&mut b, 16);
    push_i64_const(&mut b, 32);
    b.push(0x88); // i64.shr_u
    push_local_set(&mut b, 17);

    push_local_get(&mut b, 10);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 10);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // out_u32[i + 2*lb] = carry
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 6);
    push_i32_const(&mut b, 1);
    b.push(0x74);
    b.push(0x6A);
    push_i32_const(&mut b, 2);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 17);
    b.push(0xA7);
    push_store_i32(&mut b, 0);

    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 9);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // pack(SCRATCH_OUT_ADDR, la + lb, na ^ nb)
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 5);
    push_local_get(&mut b, 6);
    b.push(0x6A);
    push_local_get(&mut b, 7);
    push_local_get(&mut b, 8);
    b.push(0x73);
    push_call(&mut b, pack_fn);
    b.push(0x0F);
    b.push(0x0B);

    // Add / Sub: maxl = max(la, lb)
    push_local_get(&mut b, 5);
    push_local_get(&mut b, 6);
    b.push(0x4A);
    b.push(0x04);
    b.push(0x7F);
    push_local_get(&mut b, 5);
    b.push(0x05);
    push_local_get(&mut b, 6);
    b.push(0x0B);
    push_local_set(&mut b, 11);

    // Zero pad high limbs on lhs and rhs up to maxl
    for (addr, l_local) in [(SCRATCH_LHS_ADDR, 5u32), (SCRATCH_RHS_ADDR, 6u32)] {
        push_local_get(&mut b, l_local);
        push_local_set(&mut b, 9);
        b.push(0x02);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        push_local_get(&mut b, 9);
        push_local_get(&mut b, 11);
        b.push(0x4E);
        b.push(0x0D);
        write_u32_leb(&mut b, 1);
        push_i32_const(&mut b, addr);
        push_local_get(&mut b, 9);
        push_i32_const(&mut b, 3);
        b.push(0x74);
        b.push(0x6A);
        push_i64_const(&mut b, 0);
        push_store_i64(&mut b, 0);
        push_local_get(&mut b, 9);
        push_i32_const(&mut b, 1);
        b.push(0x6A);
        push_local_set(&mut b, 9);
        b.push(0x0C);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x0B);
    }

    // Same sign => add magnitudes
    push_local_get(&mut b, 7);
    push_local_get(&mut b, 8);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    push_i64_const(&mut b, 0);
    push_local_set(&mut b, 17); // carry = 0
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 9);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 11);
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 14);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 15);

    // s1 = wa + wb; c1 = (s1 <u wa); s2 = s1 + carry; c2 = (s2 <u s1); carry = c1 + c2
    push_local_get(&mut b, 14);
    push_local_get(&mut b, 15);
    b.push(0x7C);
    push_local_tee(&mut b, 16);
    push_local_get(&mut b, 14);
    b.push(0x54); // lt_u
    b.push(0xAD);
    push_local_set(&mut b, 18);

    push_local_get(&mut b, 16);
    push_local_get(&mut b, 17);
    b.push(0x7C);
    push_local_tee(&mut b, 16);
    push_local_get(&mut b, 17);
    b.push(0x54); // lt_u
    b.push(0xAD);
    push_local_get(&mut b, 18);
    b.push(0x7C);
    push_local_set(&mut b, 17);

    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 16);
    push_store_i64(&mut b, 0);

    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 9);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // Store trailing carry word
    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 11);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 17);
    push_store_i64(&mut b, 0);

    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 11);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_get(&mut b, 7);
    push_call(&mut b, pack_fn);
    b.push(0x0F);
    b.push(0x0B);

    // Opposite sign: compare magnitudes to choose larger - smaller
    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_local_get(&mut b, 5);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_local_get(&mut b, 6);
    push_call(&mut b, cmp_mag_fn);
    push_local_tee(&mut b, 13);
    b.push(0x45); // equal -> zero
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_i64_const(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    push_local_get(&mut b, 13);
    push_i32_const(&mut b, 0);
    b.push(0x4A); // lhs > rhs
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 7);
    push_local_set(&mut b, 12);
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 13); // no swap
    b.push(0x05);
    push_local_get(&mut b, 8);
    push_local_set(&mut b, 12);
    push_i32_const(&mut b, 1);
    push_local_set(&mut b, 13); // swap rhs - lhs
    b.push(0x0B);

    push_i64_const(&mut b, 0);
    push_local_set(&mut b, 19); // borrow = 0
    push_i32_const(&mut b, 0);
    push_local_set(&mut b, 9);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 9);
    push_local_get(&mut b, 11);
    b.push(0x4E);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    push_i32_const(&mut b, SCRATCH_LHS_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 14);
    push_i32_const(&mut b, SCRATCH_RHS_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_load_i64(&mut b, 0);
    push_local_set(&mut b, 15);

    push_local_get(&mut b, 13);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    push_local_get(&mut b, 14);
    push_local_set(&mut b, 16);
    push_local_get(&mut b, 15);
    push_local_set(&mut b, 14);
    push_local_get(&mut b, 16);
    push_local_set(&mut b, 15);
    b.push(0x0B);

    // d1 = wa - wb; b1 = (wa <u wb); d2 = d1 - borrow; b2 = (d1 <u borrow); borrow = b1 | b2
    push_local_get(&mut b, 14);
    push_local_get(&mut b, 15);
    b.push(0x7D);
    push_local_set(&mut b, 16);
    push_local_get(&mut b, 14);
    push_local_get(&mut b, 15);
    b.push(0x54);
    b.push(0xAD);
    push_local_set(&mut b, 18);

    push_local_get(&mut b, 16);
    push_local_get(&mut b, 19);
    b.push(0x7D);
    push_local_set(&mut b, 16);
    push_local_get(&mut b, 14);
    push_local_get(&mut b, 15);
    b.push(0x7D);
    push_local_get(&mut b, 19);
    b.push(0x54);
    b.push(0xAD);
    push_local_get(&mut b, 18);
    b.push(0x84);
    push_local_set(&mut b, 19);

    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    push_local_get(&mut b, 16);
    push_store_i64(&mut b, 0);

    push_local_get(&mut b, 9);
    push_i32_const(&mut b, 1);
    b.push(0x6A);
    push_local_set(&mut b, 9);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    push_i32_const(&mut b, SCRATCH_OUT_ADDR);
    push_local_get(&mut b, 11);
    push_local_get(&mut b, 12);
    push_call(&mut b, pack_fn);
    b.push(0x0B);
    b
}

/// Exit status of executables that stop on a reported runtime error (`EX_SOFTWARE`, ADR 0161).
pub const MIMOID_EXIT_RUNTIME_ERROR: i32 = 70;
/// Message written to fd 2 when a cyclic thunk has no origin (ADR 0161).
pub const DEFAULT_CYCLIC_MESSAGE: &str = "mimoid: runtime error 3: cyclic thunk\n";
/// Message written to fd 2 when `main` returns with an uncaught exception (ADR 0167).
pub(crate) const UNCAUGHT_EXCEPTION_MESSAGE: &str = "mimoid: runtime error 9: uncaught exception\n";

/// Appends `text` and its `(ptr, len)` iovec to the static data and returns the iovec address.
pub(crate) fn push_static_iov(static_data: &mut Vec<u8>, text: &[u8]) -> i32 {
    let text_addr = DATA_BASE + static_data.len() as i32;
    static_data.extend_from_slice(text);
    static_data.resize(static_data.len().next_multiple_of(8), 0);
    let iov = DATA_BASE + static_data.len() as i32;
    static_data.extend_from_slice(&text_addr.to_le_bytes());
    static_data.extend_from_slice(&(text.len() as i32).to_le_bytes());
    iov
}

/// Writes the message whose iovec address is on the operand stack, above the constant `2`
/// (fd 2), and calls `proc_exit(MIMOID_EXIT_RUNTIME_ERROR)`, without allocating or forcing
/// (ADR 0161, ADR 0163, ADR 0167).
pub(crate) fn push_runtime_error_exit(
    b: &mut Vec<u8>,
    nwritten: i32,
    fd_write: u32,
    proc_exit: u32,
) {
    push_i32_const(b, 1);
    push_i32_const(b, nwritten);
    push_call(b, fd_write);
    b.push(0x1A); // drop errno
    push_i32_const(b, MIMOID_EXIT_RUNTIME_ERROR);
    push_call(b, proc_exit);
}

/// One CAF cell in linear memory (ADR 0162, ADR 0168).
#[derive(Clone, Copy)]
pub(crate) struct WasmCafCell {
    pub(crate) addr: i32,
    pub(crate) origin: Option<u32>,
    /// Initial 32-byte contents. Single-threaded output places them in the data segment and
    /// `__mimoid_reset_heap` restores them; multi-threaded output writes them on first use.
    pub(crate) init: [u8; 32],
    /// Whether the cell lives outside the data segment and starts zeroed (multi-threaded
    /// output, ADR 0168).
    pub(crate) lazy: bool,
}

/// Initializes a lazy (multi-threaded) CAF cell on its first reference (ADR 0168). A zero tag (`+4`) marks an
/// uninitialized cell; a CAS on `+0` elects one initializer, which writes the remaining
/// words and publishes the tag last with an atomic store. Losers spin until the tag is set.
pub(crate) fn emit_caf_cell_init_mt(b: &mut Vec<u8>, cell: &WasmCafCell) {
    let words = cell.init.as_chunks::<8>().0;
    b.push(0x02); // block $done
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(b, cell.addr);
    push_atomic_load_i32(b, 4);
    b.push(0x0D); // br_if $done
    write_u32_leb(b, 0);
    b.push(0x03); // loop $retry
    b.push(BLOCKTYPE_EMPTY);
    push_i32_const(b, cell.addr);
    push_i32_const(b, 0);
    push_i32_const(b, 1);
    push_atomic_rmw_cmpxchg_i32(b, 0);
    b.push(0x45); // i32.eqz (won the CAS)
    b.push(0x04); // if
    b.push(BLOCKTYPE_EMPTY);
    for (word, chunk) in words.iter().enumerate().skip(1) {
        push_i32_const(b, cell.addr);
        push_i64_const(b, i64::from_le_bytes(*chunk));
        push_store_i64(b, (word * 8) as u32);
    }
    push_i32_const(b, cell.addr);
    push_i32_const(
        b,
        i32::from_le_bytes(cell.init[0..4].try_into().expect("4 bytes")),
    );
    push_atomic_store_i32(b, 0);
    push_i32_const(b, cell.addr);
    push_i32_const(
        b,
        i32::from_le_bytes(cell.init[4..8].try_into().expect("4 bytes")),
    );
    push_atomic_store_i32(b, 4);
    b.push(0x0C); // br $done
    write_u32_leb(b, 2);
    b.push(0x0B); // end if
    push_i32_const(b, cell.addr);
    push_atomic_load_i32(b, 4);
    b.push(0x0D); // br_if $done
    write_u32_leb(b, 1);
    b.push(0x0C); // br $retry
    write_u32_leb(b, 0);
    b.push(0x0B); // end loop
    b.push(0x0B); // end block
}

/// WASI P1 executable data used to write the cyclic-thunk message (ADR 0161).
pub(crate) struct WasmCyclicExe {
    pub(crate) fd_write: u32,
    pub(crate) proc_exit: u32,
    /// Address of the `(ptr, len)` iovec of each `origins[i].cyclic_message`.
    pub(crate) origin_iovs: Vec<i32>,
    pub(crate) default_iov: i32,
    pub(crate) nwritten: i32,
}

pub(crate) struct WasmCyclicReport<'a> {
    pub(crate) gl_error: u32,
    pub(crate) gl_error_origin: u32,
    pub(crate) caf_cells: &'a [WasmCafCell],
    /// Function-table index stored at `+16` of a thunk cell and the origin it reports.
    pub(crate) thunk_keys: &'a [(i64, u32)],
    pub(crate) exe: Option<WasmCyclicExe>,
}

/// Builds `$rt_cyclic_report(cell: i32)` (ADR 0161, ADR 0162).
///
/// Writes `ERR_CYCLIC_THUNK` and the cell's origin (`-1` when none) without allocating or
/// forcing. A CAF cell is identified by its address; any other cell by the table index at
/// `+16`. WASI P1 executables then write the message to fd 2 and call `proc_exit(70)`.
pub(crate) fn build_rt_cyclic_report(r: &WasmCyclicReport<'_>) -> Vec<u8> {
    // param 0: cell (i32); local 1: origin (i32); local 2: iovec address (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    push_i32_const(&mut b, ERR_CYCLIC_THUNK);
    push_global_set(&mut b, r.gl_error);
    push_i32_const(&mut b, -1);
    push_local_set(&mut b, 1);
    b.push(0x02); // block $found
    b.push(BLOCKTYPE_EMPTY);
    for cell in r.caf_cells {
        push_local_get(&mut b, 0);
        push_i32_const(&mut b, cell.addr);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, cell.origin.map_or(-1, |o| o as i32));
        push_local_set(&mut b, 1);
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // br $found
        b.push(0x0B);
    }
    for &(key, origin) in r.thunk_keys {
        push_local_get(&mut b, 0);
        push_load_i64(&mut b, 16);
        push_i64_const(&mut b, key);
        b.push(0x51); // i64.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        push_i32_const(&mut b, origin as i32);
        push_local_set(&mut b, 1);
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // br $found
        b.push(0x0B);
    }
    b.push(0x0B); // end $found
    push_local_get(&mut b, 1);
    push_global_set(&mut b, r.gl_error_origin);
    if let Some(exe) = &r.exe {
        push_i32_const(&mut b, exe.default_iov);
        push_local_set(&mut b, 2);
        for (idx, &iov) in exe.origin_iovs.iter().enumerate() {
            push_local_get(&mut b, 1);
            push_i32_const(&mut b, idx as i32);
            b.push(0x46); // i32.eq
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            push_i32_const(&mut b, iov);
            push_local_set(&mut b, 2);
            b.push(0x0B);
        }
        push_i32_const(&mut b, 2);
        push_local_get(&mut b, 2);
        push_runtime_error_exit(&mut b, exe.nwritten, exe.fd_write, exe.proc_exit);
    }
    b.push(0x0B);
    b
}

/// Instructions that reset the error origin to `-1` and restore every CAF cell (ADR 0161,
/// ADR 0162). Eager cells get their initial contents back; lazy cells are zeroed so the next
/// reference initializes them (ADR 0168). Appended to `__mimoid_reset_heap` and
/// `__mimoid_set_limits`.
pub(crate) fn cyclic_reset_instrs(gl_error_origin: u32, caf_cells: &[WasmCafCell]) -> Vec<u8> {
    let mut b = Vec::new();
    push_i32_const(&mut b, -1);
    push_global_set(&mut b, gl_error_origin);
    for cell in caf_cells {
        for (word, chunk) in cell.init.as_chunks::<8>().0.iter().enumerate() {
            let value = if cell.lazy {
                0
            } else {
                i64::from_le_bytes(*chunk)
            };
            push_i32_const(&mut b, cell.addr);
            push_i64_const(&mut b, value);
            push_store_i64(&mut b, (word * 8) as u32);
        }
    }
    b
}

/// Builds a zero-argument function returning the `i32` global `gl`.
pub(crate) fn build_rt_global_get_i32(gl: u32) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0);
    push_global_get(&mut b, gl);
    b.push(0x0B);
    b
}

/// Inserts `instrs` before the final `end` of a function body.
pub(crate) fn append_before_end(mut body: Vec<u8>, instrs: &[u8]) -> Vec<u8> {
    let end = body.pop();
    debug_assert_eq!(end, Some(0x0B));
    body.extend_from_slice(instrs);
    body.push(0x0B);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0191_i4_error_values_match_and_are_distinct() {
        let mut codes = std::collections::BTreeSet::new();
        for kind in RuntimeFailure::ALL {
            let code = kind.error_code();
            assert_eq!(wasm_runtime_fail_code(kind), code.cast_signed(), "{kind:?}");
            let prefix = format!("mimoid: runtime error {code}: ");
            assert!(kind.message().starts_with(&prefix), "{kind:?}");
            assert!(codes.insert(code), "{kind:?} reuses {code}");
        }
        assert!(codes.contains(&13), "{codes:?}");
    }
}
