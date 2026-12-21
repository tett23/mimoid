use super::*;
use crate::wasm_embed::GL_HEAP_PTR;

pub(super) fn build_rt_alloc(freelist_base: i32, gl_heap_in_use: Option<u32>) -> Vec<u8> {
    build_rt_alloc_impl(false, freelist_base, gl_heap_in_use)
}

pub(super) fn build_rt_drop_reuse(
    freelist_base: i32,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 7);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    if mt_meta_base.is_some() {
        // Multi-threaded CAS loop for DropReuse
        b.push(0x03); // loop
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 0);
        b.push(0x22); // local.tee 2 (rc)
        write_u32_leb(&mut b, 2);

        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x46); // rc == 1 -> unique, return src
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        // if rc == i32::MAX || rc <= 0 -> return 0
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, i32::MAX);
        b.push(0x46);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4C); // i32.le_s
        b.push(0x72); // i32.or
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        // CAS(rc -> rc - 1)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        push_atomic_rmw_cmpxchg_i32(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x47); // prev != rc
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B); // end loop

        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);

    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // Do not decrement immortal rc (i32::MAX) or already-nonpositive rc
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x47); // i32.ne
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4E); // i32.gt_s
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x22); // local.tee 2 (rc - 1)
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);

    emit_rc_zero_reclaim(
        &mut b,
        None,
        freelist_base,
        drop_fn_idx,
        gl_heap_in_use,
        None,
    );
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_rc_adjust(
    is_dup: bool,
    heap_init: i32,
    freelist_base: i32,
    _alloc_cookie: bool,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) -> Vec<u8> {
    // param 0: src (i64) -> ()
    // local 1: ptr (i32), local 2: rc (i32), local 3: bin_tag/slot_addr (i32)
    // drop-only locals: 4: tag (i32), 5: mask/len/state (i32), 6: idx (i32), 7: block_sz (i32),
    // 8: tail_child (i64), 9: cand_child (i64), 10: non_ptr_mask (i32)
    let mut b = Vec::new();
    if is_dup {
        write_u32_leb(&mut b, 1);
        write_u32_leb(&mut b, 3);
        b.push(VALTYPE_I32);
    } else {
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 7);
        b.push(VALTYPE_I32);
        write_u32_leb(&mut b, 2);
        b.push(VALTYPE_I64);
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I32);
        // Outer tail-recursion loop for O(1)-stack drop of deep chains.
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
    }

    // Reject negative / >32-bit integer or Float64 bitpatterns before wrapping to i32.
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, heap_init + 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    if mt_meta_base.is_some() {
        // Multi-threaded atomic CAS loop for Dup / Drop
        b.push(0x03); // loop
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 0);
        b.push(0x22); // local.tee 2 (rc)
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4C); // i32.le_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, i32::MAX);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(if is_dup { 0x6A } else { 0x6B }); // rc + 1 or rc - 1
        push_atomic_rmw_cmpxchg_i32(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x47); // prev != rc
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B); // end loop

        if !is_dup {
            // Only the unique thread that observed rc == 1 before decrementing reclaims the cell.
            b.push(0x20);
            write_u32_leb(&mut b, 2);
            b.push(0x41);
            write_i32_leb(&mut b, 1);
            b.push(0x46); // prev == 1
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x41);
            write_i32_leb(&mut b, 0);
            b.push(0x21);
            write_u32_leb(&mut b, 2); // local 2 = 0 for emit_rc_zero_reclaim
            emit_rc_zero_reclaim(
                &mut b,
                if is_dup { None } else { Some(heap_init) },
                freelist_base,
                drop_fn_idx,
                gl_heap_in_use,
                mt_meta_base,
            );
            b.push(0x0B);
        }
        if !is_dup {
            b.push(0x20);
            write_u32_leb(&mut b, 8);
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 8);
            b.push(0x21);
            write_u32_leb(&mut b, 0);
            b.push(0x0C);
            write_u32_leb(&mut b, 1); // branch to outer tail loop
            b.push(0x0B);
            b.push(0x0B); // end outer tail loop
        }
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4C); // i32.le_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x46); // i32.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    if is_dup {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6A);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 0);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22); // local.tee 2 (rc - 1)
        write_u32_leb(&mut b, 2);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 0);

        // If rc dropped to 0: resolve block_sz, drop traced children, account heap_in_use, and push onto freelist.
        emit_rc_zero_reclaim(
            &mut b,
            Some(heap_init),
            freelist_base,
            drop_fn_idx,
            gl_heap_in_use,
            mt_meta_base,
        );
        b.push(0x20);
        write_u32_leb(&mut b, 8);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x52); // i64.ne
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 8);
        b.push(0x21);
        write_u32_leb(&mut b, 0);
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // branch to outer tail loop
        b.push(0x0B);
        b.push(0x0B); // end outer tail loop
    }
    b.push(0x0B);
    b
}

/// Schedules a candidate child value (top of stack: `i64`) for recursive drop,
/// deferring the last valid heap pointer into `local 8` for tail-loop reclamation.
fn emit_schedule_drop_child(b: &mut Vec<u8>, _heap_init: i32, drop_fn_idx: u32) {
    b.push(0x21); // local.set 9 (cand)
    write_u32_leb(b, 9);
    b.push(0x20);
    write_u32_leb(b, 8);
    b.push(0x42);
    write_i64_leb(b, 0);
    b.push(0x52); // i64.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 8);
    b.push(0x10);
    write_u32_leb(b, drop_fn_idx);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(b, 9);
    b.push(0x21);
    write_u32_leb(b, 8);
}

/// Emits Wasm instructions to reclaim a cell whose `rc` (local 2) just dropped to 0,
/// recursively dropping traced children, updating `gl_heap_in_use`, and pushing onto `freelist_base`.
fn emit_rc_zero_reclaim(
    b: &mut Vec<u8>,
    tail_loop_heap_init: Option<i32>,
    freelist_base: i32,
    drop_fn_idx: u32,
    gl_heap_in_use: Option<u32>,
    mt_meta_base: Option<i32>,
) {
    b.push(0x20);
    write_u32_leb(b, 2);
    b.push(0x45); // i32.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);

    // local 3 = bin_tag = [ptr - 8]
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x6B);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x22);
    write_u32_leb(b, 3);

    // Compute local 7 = block_sz
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    for (idx, &sz) in [16i32, 24, 32, 48, 64, 96, 128].iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, 3);
        b.push(0x41);
        write_i32_leb(b, idx as i32);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x41);
        write_i32_leb(b, sz);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x0C);
        write_u32_leb(b, 1);
        b.push(0x0B);
    }
    b.push(0x41);
    write_i32_leb(b, 256);
    b.push(0x21);
    write_u32_leb(b, 7);
    b.push(0x0B);
    b.push(0x05);
    if gl_heap_in_use.is_some() {
        b.push(0x20);
        write_u32_leb(b, 3);
        b.push(0x41);
        write_i32_leb(b, -1);
        b.push(0x46);
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x41);
        write_i32_leb(b, 4);
        b.push(0x6B);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 0);
        b.push(0x41);
        write_i32_leb(b, 0x4D49_4D4F_u32 as i32);
        b.push(0x46);
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x41);
        write_i32_leb(b, 16);
        b.push(0x6B);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
        b.push(0x0B);
    } else {
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 7);
    }
    b.push(0x0B);

    // Recursively drop traced child fields (including TAG_CLOSURE and TAG_TRAMP_MORE captures).
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x22);
    write_u32_leb(b, 4); // tag
    // if tag == TAG_CLOSURE || tag == TAG_TRAMP_MORE || tag == TAG_MUTARRAY
    b.push(0x41);
    write_i32_leb(b, TAG_CLOSURE);
    b.push(0x46);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_TRAMP_MORE as i32);
    b.push(0x46);
    b.push(0x72);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_MUTARRAY);
    b.push(0x46);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 10 = non_ptr_mask ([ptr + 12] for TAG_TRAMP_MORE, 0 otherwise)
    if tail_loop_heap_init.is_some() {
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x41);
        write_i32_leb(b, TAG_TRAMP_MORE as i32);
        b.push(0x46);
        b.push(0x04);
        b.push(0x7F); // i32
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x28);
        write_u32_leb(b, 2);
        write_u32_leb(b, 12);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(b, 0);
        b.push(0x0B);
        b.push(0x21);
        write_u32_leb(b, 10);
    }
    // local 4 = elem_base (16 for TAG_MUTARRAY, 24 for TAG_TRAMP_MORE, 32 for TAG_CLOSURE)
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_MUTARRAY);
    b.push(0x46);
    b.push(0x04);
    b.push(0x7F); // i32
    b.push(0x41);
    write_i32_leb(b, 16);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_CLOSURE);
    b.push(0x46);
    b.push(0x04);
    b.push(0x7F); // i32
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x21);
    write_u32_leb(b, 5); // cap_count / len
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6); // idx = 0
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if idx >=u count
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + elem_base + 8) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // skip if (non_ptr_mask & 1) != 0, and shift non_ptr_mask >>= 1
    if let Some(heap_init) = tail_loop_heap_init {
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x41);
        write_i32_leb(b, 1);
        b.push(0x71);
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x41);
        write_i32_leb(b, 1);
        b.push(0x76);
        b.push(0x21);
        write_u32_leb(b, 10);
        b.push(0x45); // i32.eqz -> if (bit == 0) drop child
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // rt.drop([ptr + elem_base + (idx << 3)])
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x6A);
        b.push(0x20);
        write_u32_leb(b, 6);
        b.push(0x41);
        write_i32_leb(b, 3);
        b.push(0x74);
        b.push(0x6A);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
        b.push(0x0B);
    } else {
        b.push(0x20);
        write_u32_leb(b, 1);
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x6A);
        b.push(0x20);
        write_u32_leb(b, 6);
        b.push(0x41);
        write_i32_leb(b, 3);
        b.push(0x74);
        b.push(0x6A);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else if tag == TAG_THUNK
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x41);
    write_i32_leb(b, TAG_THUNK as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x22);
    write_u32_leb(b, 5); // state
    b.push(0x41);
    write_i32_leb(b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // EVALUATED: drop [ptr + 24] iff (meta & 0x8000_0000) != 0
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x41);
    write_i32_leb(b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4F);
    b.push(0x72);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 24);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    b.push(0x05);
    // UNFORCED: drop cap_count = (meta & 0x7FFF_FFFF) captures starting at offset 24
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 5 = cap_count, local 6 = idx = 0
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x41);
    write_i32_leb(b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x4F); // idx >=u cap_count
    b.push(0x0D);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 24);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else: if constructor with arity > 32, scan all fields (ptr_mask for 0..31, uniform boxing for 32..arity)
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x22);
    write_u32_leb(b, 5); // arity
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4D); // i32.gt_u
    for &non_con_tag in &[
        TAG_BYTEARRAY,
        TAG_STRING,
        TAG_BIGINT as i32,
        TAG_BOXED_I64 as i32,
        TAG_BOXED_F64 as i32,
        TAG_HOST_OPAQUE as i32,
        TAG_TRAMP_DONE as i32,
    ] {
        b.push(0x20);
        write_u32_leb(b, 4);
        b.push(0x41);
        write_i32_leb(b, non_con_tag);
        b.push(0x47); // i32.ne
        b.push(0x71); // i32.and
    }
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // local 4 = arity; local 5 = ptr_mask; local 6 = idx = 0
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x21);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if idx >=u arity
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x20);
    write_u32_leb(b, 4);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + 24) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // if idx >=u 32 || (mask & 1) != 0 -> rt.drop([ptr + 16 + (idx << 3)])
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 32);
    b.push(0x4F);
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x71);
    b.push(0x72); // i32.or
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    // mask >>= 1 (unsigned); idx += 1
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x76);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x05);
    // else: scan ptr_mask at [ptr + 12]
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x22);
    write_u32_leb(b, 5); // mask
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, 6); // idx = 0
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // break if mask == 0
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // break if block_sz != 0 && ((idx << 3) + 24) >u block_sz
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x47);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, 7);
    b.push(0x4B);
    b.push(0x71);
    b.push(0x0D);
    write_u32_leb(b, 1);
    // if (mask & 1) != 0 -> rt.drop([ptr + 16 + (idx << 3)])
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    if let Some(heap_init) = tail_loop_heap_init {
        emit_schedule_drop_child(b, heap_init, drop_fn_idx);
    } else {
        b.push(0x10);
        write_u32_leb(b, drop_fn_idx);
    }
    b.push(0x0B);
    // mask >>= 1 (unsigned); idx += 1
    b.push(0x20);
    write_u32_leb(b, 5);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x76);
    b.push(0x21);
    write_u32_leb(b, 5);
    b.push(0x20);
    write_u32_leb(b, 6);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, 6);
    b.push(0x0C);
    write_u32_leb(b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    if let Some(mt_base) = mt_meta_base {
        if gl_heap_in_use.is_some() {
            b.push(0x20);
            write_u32_leb(b, 7);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x41);
            write_i32_leb(b, mt_base + 12);
            b.push(0x20);
            write_u32_leb(b, 7);
            push_atomic_rmw_sub_i32(b, 0);
            b.push(0x1A);
            b.push(0x0B);
        }
    } else if let Some(g) = gl_heap_in_use {
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x23);
        write_u32_leb(b, g);
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0xAD);
        b.push(0x5A); // i64.ge_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x23);
        write_u32_leb(b, g);
        b.push(0x20);
        write_u32_leb(b, 7);
        b.push(0xAD);
        b.push(0x7D); // i64.sub
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(0x05);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x24);
        write_u32_leb(b, g);
        b.push(0x0B);
        b.push(0x0B);
    }

    // Push ptr onto freelist[bin_tag] if bin_tag <u 8.
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x41);
    write_i32_leb(b, 8);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_lock(b, mt_base + 4);
    }
    b.push(0x41);
    write_i32_leb(b, freelist_base);
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x41);
    write_i32_leb(b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // slot_addr
    b.push(0x21);
    write_u32_leb(b, 3);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x28);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0); // old_head
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8); // [ptr + 8] = old_head
    b.push(0x20);
    write_u32_leb(b, 3);
    b.push(0x20);
    write_u32_leb(b, 1);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0); // [slot_addr] = ptr
    if let Some(mt_base) = mt_meta_base {
        emit_wasm_spin_unlock(b, mt_base + 4);
    }
    b.push(0x0B);
    b.push(0x0B);
}

pub(super) fn build_rt_thunk_id(dup_fn: u32) -> Vec<u8> {
    // param 0: thunk_ptr (i64) -> i64
    // Returns the adopted child thunk stored in capture slot 0 ([ptr + 24]),
    // retaining an owned reference because build_rt_force drops capture slots after return.
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, dup_fn);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0B);
    b
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_rt_force(
    rt: RtFns,
    force_fn_idx: u32,
    ty_thunk: u32,
    ty_thunk_cont: u32,
    has_thunk_table: bool,
    thunk_id_table_idx: Option<u32>,
    gl_error: Option<u32>,
    cyclic_report_fn: u32,
    trap_on_error: bool,
    exc_active_gl: Option<u32>,
    mt_meta_base: Option<i32>,
    gl_tid: Option<u32>,
    cont_globals: Option<ThunkContGlobals>,
) -> Vec<u8> {
    if mt_meta_base.is_none() {
        if let Some(cg) = cont_globals {
            return build_rt_force_iter_cont(
                rt,
                ty_thunk,
                ty_thunk_cont,
                has_thunk_table,
                thunk_id_table_idx,
                gl_error,
                cyclic_report_fn,
                trap_on_error,
                exc_active_gl,
                cg,
            );
        }
        return build_rt_force_iter(
            rt,
            ty_thunk,
            has_thunk_table,
            thunk_id_table_idx,
            gl_error,
            cyclic_report_fn,
            trap_on_error,
            exc_active_gl,
        );
    }
    // param 0: val (i64) -> i64
    // local 1: ptr (i32), local 2: state (i32, reused as inner ptr2 / cap idx), local 3: meta (i32),
    // local 4: saved_code_idx (i64), local 5: res (i64), local 6: old_res (i64)
    // local 7 (MT only): my_tid (i32)
    let is_mt = mt_meta_base.is_some();
    let mut b = Vec::new();
    write_u32_leb(&mut b, if is_mt { 3 } else { 2 });
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I64);
    if is_mt {
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I32);
    }

    // Reject 64-bit integers outside 32-bit Wasm linear address space.
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // ptr = i32.wrap(val)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    // if ptr < DATA_BASE || (ptr & 7) != 0 -> return val
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x49); // i32.lt_u
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45);
    b.push(0x45); // (ptr & 7) != 0
    b.push(0x72); // i32.or
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // if [ptr + 4] != TAG_THUNK -> return val
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    if let (Some(mt_base), Some(tid_gl)) = (mt_meta_base, gl_tid) {
        // Initialize per-thread/instance non-zero thread ID in $tid if 0.
        b.push(0x23);
        write_u32_leb(&mut b, tid_gl);
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x45); // i32.eqz
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x41);
        write_i32_leb(&mut b, mt_base + 8);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        push_atomic_rmw_add_i32(&mut b, 0);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6A);
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x24);
        write_u32_leb(&mut b, tid_gl);
        b.push(0x0B);

        // loop $force_loop
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 8);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
    } else {
        // state = [ptr + 8]
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
    }

    // if state == THUNK_EVALUATED (2)
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x0F);
    b.push(0x0B);

    // if state == THUNK_STATE_EVALUATING (1)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if is_mt {
        // Check if owner_tid == my_tid -> ERR_CYCLIC_THUNK; else wait32 and retry.
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        push_atomic_load_i32(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        b.push(0x46); // owner == my_tid
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x10);
        write_u32_leb(&mut b, cyclic_report_fn); // ADR 0161
        if trap_on_error {
            b.push(0x00); // unreachable
        } else {
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
        }
        b.push(0x0B);
        // memory.atomic.wait32(ptr + 8, EVALUATING, -1)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
        b.push(0x42);
        write_i64_leb(&mut b, -1);
        push_atomic_wait32(&mut b, 8);
        b.push(0x1A); // drop wait result
        b.push(0x0C);
        write_u32_leb(&mut b, 1); // br $force_loop
        b.push(0x0B);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x10);
        write_u32_leb(&mut b, cyclic_report_fn); // ADR 0161
        if trap_on_error {
            b.push(0x00); // unreachable
        } else {
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
        }
        b.push(0x0B);
    }

    if is_mt {
        // Attempt CAS(UNFORCED -> EVALUATING); if lost, retry $force_loop.
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATING as i32);
        push_atomic_rmw_cmpxchg_i32(&mut b, 8);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x47); // prev != UNFORCED
        b.push(0x0D);
        write_u32_leb(&mut b, 0); // br_if $force_loop
    }

    // state == UNFORCED (0): load saved_code_idx=[ptr+16], saved_meta=[ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // [ptr+8]=EVALUATING (already set by CAS in MT); in MT store owner_tid at [ptr+16]
    if !is_mt {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        push_atomic_store_i32(&mut b, 16);
    }

    // res = call_indirect(ty_thunk, i64.extend_i32_u(ptr), i32.wrap(saved_code_idx))
    if has_thunk_table {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0xA7); // i32.wrap_i64
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_thunk);
        write_u32_leb(&mut b, 0); // table 0
    } else {
        b.push(0x00); // unreachable (no AllocThunk exists in module)
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    if let Some(ea) = exc_active_gl {
        b.push(0x23);
        write_u32_leb(&mut b, ea);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        if is_mt {
            push_atomic_store_i32(&mut b, 8);
        } else {
            b.push(0x36);
            write_u32_leb(&mut b, 2);
            write_u32_leb(&mut b, 8);
        }
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);
    }

    if let Some(gl_err) = gl_error
        && !trap_on_error
    {
        b.push(0x23);
        write_u32_leb(&mut b, gl_err);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        if is_mt {
            push_atomic_store_i32(&mut b, 8);
        } else {
            b.push(0x36);
            write_u32_leb(&mut b, 2);
            write_u32_leb(&mut b, 8);
        }
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);
    }

    // If evaluation returned another thunk (only possible when result_traced), force it to WHNF before caching.
    {
        let force_fn = force_fn_idx;
        b.push(0x20);
        write_u32_leb(&mut b, 3);
        b.push(0x41);
        write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // if res < 0x1_0000_0000
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x42);
        write_i64_leb(&mut b, 0x1_0000_0000);
        b.push(0x53); // i64.lt_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // local 2 (ptr2) = i32.wrap(res)
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        // Check DATA_BASE <= ptr2 && (ptr2 & 7) == 0 && [ptr2+4] == TAG_THUNK
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4F); // i32.ge_u
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71);
        b.push(0x45); // (ptr2 & 7) == 0
        b.push(0x71); // i32.and
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_THUNK as i32);
        b.push(0x46); // i32.eq
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // old_res (local 6) = res (local 5)
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x21);
        write_u32_leb(&mut b, 6);
        // res = force(old_res)
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0x10);
        write_u32_leb(&mut b, force_fn);
        b.push(0x21);
        write_u32_leb(&mut b, 5);
        // drop(old_res)
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0x10);
        write_u32_leb(&mut b, rt.drop);
        if let Some(ea) = exc_active_gl {
            b.push(0x23);
            write_u32_leb(&mut b, ea);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x20);
            write_u32_leb(&mut b, 4);
            b.push(0x37);
            write_u32_leb(&mut b, 3);
            write_u32_leb(&mut b, 16);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x41);
            write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
            if is_mt {
                push_atomic_store_i32(&mut b, 8);
            } else {
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 8);
            }
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
            b.push(0x0B);
        }
        if let Some(gl_err) = gl_error
            && !trap_on_error
        {
            b.push(0x23);
            write_u32_leb(&mut b, gl_err);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x20);
            write_u32_leb(&mut b, 4);
            b.push(0x37);
            write_u32_leb(&mut b, 3);
            write_u32_leb(&mut b, 16);
            b.push(0x20);
            write_u32_leb(&mut b, 1);
            b.push(0x41);
            write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
            if is_mt {
                push_atomic_store_i32(&mut b, 8);
            } else {
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 8);
            }
            b.push(0x42);
            write_i64_leb(&mut b, 0);
            b.push(0x0F);
            b.push(0x0B);
        }
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
    }

    // Drop captures [ptr + 24 + i*8] for i in 0..(saved_meta & 0x7FFF_FFFF).
    // local 2 = i = 0; cap_count = local 3 & 0x7FFF_FFFF.
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x4F); // i >=u cap_count
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // traced_bit = saved_meta & 0x8000_0000
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // [ptr+24]=res, [ptr+12]=traced_bit (cap_count=0), [ptr+16]=0, [ptr+8]=EVALUATED
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    if is_mt {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
        push_atomic_store_i32(&mut b, 8);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, -1);
        push_atomic_notify(&mut b, 8);
        b.push(0x1A); // drop notify count
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
    }

    // dup res if traced_bit != 0
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    if is_mt {
        b.push(0x0F); // return from inside loop
        b.push(0x0B); // end loop
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x0B);
    b
}

#[allow(clippy::too_many_arguments)]
fn build_rt_force_iter(
    rt: RtFns,
    ty_thunk: u32,
    has_thunk_table: bool,
    thunk_id_table_idx: Option<u32>,
    gl_error: Option<u32>,
    cyclic_report_fn: u32,
    trap_on_error: bool,
    exc_active_gl: Option<u32>,
) -> Vec<u8> {
    // param 0: val (i64) -> i64
    // local 1: ptr (i32), local 2: state / cap_idx / res_ptr (i32), local 3: meta (i32),
    // local 4: saved_code_idx / child (i64), local 5: res (i64), local 6: pending_head (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I64);

    // Reject 64-bit integers outside 32-bit Wasm linear address space.
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // ptr = i32.wrap(val)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    // if ptr < DATA_BASE || (ptr & 7) != 0 -> return val
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x49); // i32.lt_u
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45);
    b.push(0x45); // (ptr & 7) != 0
    b.push(0x72); // i32.or
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // if [ptr + 4] != TAG_THUNK -> dup(val); return val
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // pending_head = 0
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);

    // block $err_unwind
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    // loop $force_loop
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);

    // state = [ptr + 8]
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x22);
    write_u32_leb(&mut b, 2);

    // if state == THUNK_STATE_EVALUATED
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // res = [ptr + 24]; meta = [ptr + 12]
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x05); // else (state != EVALUATED)

    // if state == THUNK_STATE_BLACKHOLE
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, cyclic_report_fn); // ADR 0161
    if trap_on_error {
        b.push(0x00); // unreachable
    } else {
        b.push(0x0C);
        write_u32_leb(&mut b, 3); // br $err_unwind (leave cur as BLACKHOLE)
    }
    b.push(0x0B); // end if BLACKHOLE

    // state == UNFORCED: load saved_code_idx=[ptr+16], saved_meta=[ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // [ptr + 8] = THUNK_STATE_BLACKHOLE
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);

    // res = call_indirect(ty_thunk, i64.extend_i32_u(ptr), i32.wrap(saved_code_idx))
    if has_thunk_table {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD); // i64.extend_i32_u
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0xA7); // i32.wrap_i64
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_thunk);
        write_u32_leb(&mut b, 0); // table 0
    } else {
        b.push(0x00);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    if let Some(ea) = exc_active_gl {
        b.push(0x23);
        write_u32_leb(&mut b, ea);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x0C);
        write_u32_leb(&mut b, 3); // br $err_unwind
        b.push(0x0B);
    }
    if let Some(gl_err) = gl_error
        && !trap_on_error
    {
        b.push(0x23);
        write_u32_leb(&mut b, gl_err);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x0C);
        write_u32_leb(&mut b, 3); // br $err_unwind
        b.push(0x0B);
    }

    // Drop captures [ptr + 24 + i*8] for i in 0..(meta & 0x7FFF_FFFF).
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x4F); // i >=u cap_count
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // meta = meta & 0x8000_0000; [ptr + 12] = meta
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);

    // If result_traced && is_thunk(res): push cur onto pending_head and loop with cur = res.
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x53); // i64.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2); // res_ptr
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x4F); // i32.ge_u
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45); // (res_ptr & 7) == 0
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x46); // i32.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // [ptr + 24] = pending_head; pending_head = extend_u(ptr); ptr = res_ptr; br $force_loop
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 5); // br $force_loop
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    // Ensure state != THUNK_STATE_EVALUATED before falling through to $unwind_loop.
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    b.push(0x0B); // end if state == EVALUATED / else

    // loop $unwind_loop
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if state != THUNK_STATE_EVALUATED: write cached value and mark EVALUATED.
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x0B);

    // if meta != 0: dup(res)
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);

    // if pending_head == 0: return res
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x50); // i64.eqz
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x0F);
    b.push(0x0B);

    // drop(cur); cur = pending_head; pending_head = [cur+24]; meta = [cur+12]; state = UNFORCED
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xA7); // i32.wrap_i64
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 0); // br $unwind_loop
    b.push(0x0B); // end $unwind_loop

    b.push(0x0B); // end $force_loop
    b.push(0x0B); // end $err_unwind

    if let Some(thunk_id_idx) = thunk_id_table_idx {
        // block $err_done; loop $err_loop
        b.push(0x02);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        // if pending_head == 0: br $err_done
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0x50); // i64.eqz
        b.push(0x0D);
        write_u32_leb(&mut b, 1);
        // child (local 4) = i64.extend_i32_u(ptr)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD);
        b.push(0x21);
        write_u32_leb(&mut b, 4);
        // ptr = i32.wrap(pending_head); pending_head = [ptr + 24]
        b.push(0x20);
        write_u32_leb(&mut b, 6);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 1);
        b.push(0x29);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 24);
        b.push(0x21);
        write_u32_leb(&mut b, 6);
        // [ptr + 24] = child
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 24);
        // [ptr + 16] = thunk_id_table_idx
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, i64::from(thunk_id_idx));
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, 16);
        // [ptr + 12] = 0x8000_0001 (result_traced=1, cap_count=1)
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, 0x8000_0001_u32 as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 12);
        // [ptr + 8] = THUNK_STATE_UNFORCED
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x41);
        write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
        b.push(0x36);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x0C);
        write_u32_leb(&mut b, 0); // br $err_loop
        b.push(0x0B); // end $err_loop
        b.push(0x0B); // end $err_done
    }

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

#[allow(clippy::too_many_arguments)]
fn build_rt_force_iter_cont(
    rt: RtFns,
    ty_thunk: u32,
    ty_thunk_cont: u32,
    has_thunk_table: bool,
    thunk_id_table_idx: Option<u32>,
    gl_error: Option<u32>,
    cyclic_report_fn: u32,
    trap_on_error: bool,
    exc_active_gl: Option<u32>,
    cg: ThunkContGlobals,
) -> Vec<u8> {
    // Explicit chunked ForceContFrame stack state machine (root ADR 0160).
    // ForceContChunk (4096 B): +0 prev_chunk (u64), +8 capacity (u64 = 168), +16 frames[0..168]
    // ForceContFrame (24 B):   +0 thunk_ptr (u64), +8 cont_fn (u64), +16 saved_pending_head (u64)
    const CHUNK_BYTES: i32 = 4096;
    const CHUNK_CAP: i32 = 168;
    const FRAME_BYTES: i32 = 24;

    const PHASE_FORCE: i32 = 0;
    const PHASE_RESUME_CONT: i32 = 1;
    const PHASE_AFTER_THUNK_RETURNED: i32 = 2;
    const PHASE_UNWIND_CACHE: i32 = 3;
    const PHASE_AFTER_CUR_EVALUATED: i32 = 4;
    const PHASE_DISPATCH_AFTER_VALUE: i32 = 5;
    const PHASE_ERR_UNWIND: i32 = 6;

    // param 0: val (i64) -> i64
    // i32 locals: 1 ptr, 2 tmp, 3 meta, 7 base_cont_len, 8 phase, 10 chunk, 11 frame_off, 12 tmp2
    // i64 locals: 4 tmp_i64, 5 res, 6 pending_head, 9 cur_i64
    let mut b = Vec::new();
    // 1..3 (3 x i32), 4..6 (3 x i64), 7..8 (2 x i32), 9 (1 x i64), 10..12 (3 x i32)
    write_u32_leb(&mut b, 5);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    let emit_push_frame =
        |b: &mut Vec<u8>, thunk_ptr_local: u32, cont_fn_local: u32, saved_pending_local: u32| {
            // tmp2 = cont_len; idx (local 2) = tmp2 % CHUNK_CAP
            b.push(0x23);
            write_u32_leb(b, cg.cont_len);
            b.push(0x22);
            write_u32_leb(b, 12);
            b.push(0x41);
            write_i32_leb(b, CHUNK_CAP);
            b.push(0x70); // i32.rem_u
            b.push(0x22);
            write_u32_leb(b, 2);

            // if idx == 0: pop free chunk or bump allocate CHUNK_BYTES from GL_HEAP_PTR
            b.push(0x45);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x23);
            write_u32_leb(b, cg.cont_free);
            b.push(0x22);
            write_u32_leb(b, 10);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, 10);
            b.push(0x29);
            write_u32_leb(b, 3);
            write_u32_leb(b, 0);
            b.push(0xA7);
            b.push(0x24);
            write_u32_leb(b, cg.cont_free);
            b.push(0x05);
            // chunk = (GL_HEAP_PTR + 7) & -8
            b.push(0x23);
            write_u32_leb(b, GL_HEAP_PTR);
            b.push(0x41);
            write_i32_leb(b, 7);
            b.push(0x6A);
            b.push(0x41);
            write_i32_leb(b, -8);
            b.push(0x71);
            b.push(0x22);
            write_u32_leb(b, 10);
            // new_end (local 11) = chunk + CHUNK_BYTES
            b.push(0x41);
            write_i32_leb(b, CHUNK_BYTES);
            b.push(0x6A);
            b.push(0x22);
            write_u32_leb(b, 11);
            // needed_pages = (new_end + 65535) >> 16; cur_pages (local 12) = memory.size
            b.push(0x41);
            write_i32_leb(b, 65535);
            b.push(0x6A);
            b.push(0x41);
            write_i32_leb(b, 16);
            b.push(0x76);
            b.push(0x3F);
            b.push(0x00);
            b.push(0x22);
            write_u32_leb(b, 12);
            b.push(0x4B); // i32.gt_u
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, 11);
            b.push(0x41);
            write_i32_leb(b, 65535);
            b.push(0x6A);
            b.push(0x41);
            write_i32_leb(b, 16);
            b.push(0x76);
            b.push(0x20);
            write_u32_leb(b, 12);
            b.push(0x6B);
            b.push(0x40);
            b.push(0x00); // memory.grow
            b.push(0x41);
            write_i32_leb(b, -1);
            b.push(0x46);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x00); // unreachable (OOM)
            b.push(0x0B);
            b.push(0x0B);
            b.push(0x20);
            write_u32_leb(b, 11);
            b.push(0x24);
            write_u32_leb(b, GL_HEAP_PTR);
            b.push(0x0B);

            // [chunk + 0] = extend_u(cont_head); [chunk + 8] = CHUNK_CAP; cont_head = chunk
            b.push(0x20);
            write_u32_leb(b, 10);
            b.push(0x23);
            write_u32_leb(b, cg.cont_head);
            b.push(0xAD);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, 10);
            b.push(0x42);
            write_i64_leb(b, i64::from(CHUNK_CAP));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, 10);
            b.push(0x24);
            write_u32_leb(b, cg.cont_head);
            b.push(0x0B);

            // frame_off (local 11) = cont_head + 16 + idx * 24
            b.push(0x23);
            write_u32_leb(b, cg.cont_head);
            b.push(0x41);
            write_i32_leb(b, 16);
            b.push(0x6A);
            b.push(0x20);
            write_u32_leb(b, 2);
            b.push(0x41);
            write_i32_leb(b, FRAME_BYTES);
            b.push(0x6C);
            b.push(0x6A);
            b.push(0x22);
            write_u32_leb(b, 11);

            // [frame_off + 0] = extend_u(thunk_ptr)
            b.push(0x20);
            write_u32_leb(b, thunk_ptr_local);
            b.push(0xAD);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 0);
            // [frame_off + 8] = cont_fn
            b.push(0x20);
            write_u32_leb(b, 11);
            b.push(0x20);
            write_u32_leb(b, cont_fn_local);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 8);
            // [frame_off + 16] = saved_pending_head
            b.push(0x20);
            write_u32_leb(b, 11);
            b.push(0x20);
            write_u32_leb(b, saved_pending_local);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);

            // cont_len += 1
            b.push(0x23);
            write_u32_leb(b, cg.cont_len);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x6A);
            b.push(0x24);
            write_u32_leb(b, cg.cont_len);
        };

    let emit_pop_frame = |b: &mut Vec<u8>| {
        // tmp2 = cont_len - 1; cont_len = tmp2
        b.push(0x23);
        write_u32_leb(b, cg.cont_len);
        b.push(0x41);
        write_i32_leb(b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(b, 12);
        b.push(0x24);
        write_u32_leb(b, cg.cont_len);
        // idx (local 2) = tmp2 % CHUNK_CAP
        b.push(0x20);
        write_u32_leb(b, 12);
        b.push(0x41);
        write_i32_leb(b, CHUNK_CAP);
        b.push(0x70);
        b.push(0x21);
        write_u32_leb(b, 2);
        // chunk = cont_head
        b.push(0x23);
        write_u32_leb(b, cg.cont_head);
        b.push(0x22);
        write_u32_leb(b, 10);
        // frame_off = chunk + 16 + idx * 24
        b.push(0x41);
        write_i32_leb(b, 16);
        b.push(0x6A);
        b.push(0x20);
        write_u32_leb(b, 2);
        b.push(0x41);
        write_i32_leb(b, FRAME_BYTES);
        b.push(0x6C);
        b.push(0x6A);
        b.push(0x22);
        write_u32_leb(b, 11);
        // ptr = i32.wrap([frame_off + 0])
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        b.push(0xA7);
        b.push(0x21);
        write_u32_leb(b, 1);
        // tmp_i64 = [frame_off + 8]
        b.push(0x20);
        write_u32_leb(b, 11);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 8);
        b.push(0x21);
        write_u32_leb(b, 4);
        // pending_head = [frame_off + 16]
        b.push(0x20);
        write_u32_leb(b, 11);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 16);
        b.push(0x21);
        write_u32_leb(b, 6);
        // if idx == 0: unlink chunk into cont_free
        b.push(0x20);
        write_u32_leb(b, 2);
        b.push(0x45);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x29);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        b.push(0xA7);
        b.push(0x24);
        write_u32_leb(b, cg.cont_head);
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x23);
        write_u32_leb(b, cg.cont_free);
        b.push(0xAD);
        b.push(0x37);
        write_u32_leb(b, 3);
        write_u32_leb(b, 0);
        b.push(0x20);
        write_u32_leb(b, 10);
        b.push(0x24);
        write_u32_leb(b, cg.cont_free);
        b.push(0x0B);
    };

    let emit_unwind_pending = |b: &mut Vec<u8>| {
        if let Some(thunk_id_idx) = thunk_id_table_idx {
            b.push(0x02);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x03);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, 6);
            b.push(0x50);
            b.push(0x0D);
            write_u32_leb(b, 1);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, 6);
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, 1);
            b.push(0x29);
            write_u32_leb(b, 3);
            write_u32_leb(b, 24);
            b.push(0x21);
            write_u32_leb(b, 6);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x20);
            write_u32_leb(b, 4);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 24);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x42);
            write_i64_leb(b, i64::from(thunk_id_idx));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x41);
            write_i32_leb(b, 0x8000_0001_u32 as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x41);
            write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x0C);
            write_u32_leb(b, 0);
            b.push(0x0B);
            b.push(0x0B);
        }
    };

    let emit_check_exc_and_yield = |b: &mut Vec<u8>, depth_to_sm: u32| {
        if let Some(ea) = exc_active_gl {
            b.push(0x23);
            write_u32_leb(b, ea);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x41);
            write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x41);
            write_i32_leb(b, PHASE_ERR_UNWIND);
            b.push(0x21);
            write_u32_leb(b, 8);
            b.push(0x0C);
            write_u32_leb(b, depth_to_sm + 1);
            b.push(0x0B);
        }
        if let Some(gl_err) = gl_error
            && !trap_on_error
        {
            b.push(0x23);
            write_u32_leb(b, gl_err);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, 1);
            b.push(0x41);
            write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x41);
            write_i32_leb(b, PHASE_ERR_UNWIND);
            b.push(0x21);
            write_u32_leb(b, 8);
            b.push(0x0C);
            write_u32_leb(b, depth_to_sm + 1);
            b.push(0x0B);
        }
        b.push(0x23);
        write_u32_leb(b, cg.yield_cont);
        b.push(0x50);
        b.push(0x45);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x23);
        write_u32_leb(b, cg.yield_child);
        b.push(0x21);
        write_u32_leb(b, 9);
        b.push(0x23);
        write_u32_leb(b, cg.yield_cont);
        b.push(0x42);
        write_i64_leb(b, 1);
        b.push(0x7D);
        b.push(0x21);
        write_u32_leb(b, 4);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x24);
        write_u32_leb(b, cg.yield_child);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x24);
        write_u32_leb(b, cg.yield_cont);
        emit_push_frame(b, 1, 4, 6);
        b.push(0x42);
        write_i64_leb(b, 0);
        b.push(0x21);
        write_u32_leb(b, 6);
        b.push(0x41);
        write_i32_leb(b, PHASE_FORCE);
        b.push(0x21);
        write_u32_leb(b, 8);
        b.push(0x0C);
        write_u32_leb(b, depth_to_sm + 1);
        b.push(0x0B);
    };

    b.push(0x23);
    write_u32_leb(&mut b, cg.cont_len);
    b.push(0x21);
    write_u32_leb(&mut b, 7);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 9);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_FORCE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);

    // loop $sm
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);

    // PHASE_FORCE (0)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_FORCE);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x5A); // i64.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_DISPATCH_AFTER_VALUE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x49); // i32.lt_u
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45);
    b.push(0x45);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_DISPATCH_AFTER_VALUE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x47);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_DISPATCH_AFTER_VALUE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_CUR_EVALUATED);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, cyclic_report_fn); // ADR 0161
    if trap_on_error {
        b.push(0x00);
    } else {
        b.push(0x41);
        write_i32_leb(&mut b, PHASE_ERR_UNWIND);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        b.push(0x0C);
        write_u32_leb(&mut b, 2);
    }
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_BLACKHOLE as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    if has_thunk_table {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0xA7);
        b.push(0x11);
        write_u32_leb(&mut b, ty_thunk);
        write_u32_leb(&mut b, 0);
    } else {
        b.push(0x00);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    emit_check_exc_and_yield(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_THUNK_RETURNED);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B); // end PHASE_FORCE

    // PHASE_RESUME_CONT (1)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_RESUME_CONT);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    emit_pop_frame(&mut b);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    if has_thunk_table {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0xAD);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0xA7);
        b.push(0x11);
        write_u32_leb(&mut b, ty_thunk_cont);
        write_u32_leb(&mut b, 0);
    } else {
        b.push(0x00);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
    }
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    emit_check_exc_and_yield(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_THUNK_RETURNED);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B); // end PHASE_RESUME_CONT

    // PHASE_AFTER_THUNK_RETURNED (2)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_THUNK_RETURNED);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FFF_FFFF);
    b.push(0x71);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0x8000_0000_u32 as i32);
    b.push(0x71);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 0x1_0000_0000);
    b.push(0x54); // i64.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x4F);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71);
    b.push(0x45);
    b.push(0x71);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_THUNK as i32);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x21);
    write_u32_leb(&mut b, 9);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_FORCE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 5);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_UNWIND_CACHE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B); // end PHASE_AFTER_THUNK_RETURNED

    // PHASE_UNWIND_CACHE (3)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_UNWIND_CACHE);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_EVALUATED as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_CUR_EVALUATED);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B); // end PHASE_UNWIND_CACHE

    // PHASE_AFTER_CUR_EVALUATED (4)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_AFTER_CUR_EVALUATED);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x50);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_UNWIND_CACHE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_DISPATCH_AFTER_VALUE);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 1);
    b.push(0x0B); // end PHASE_AFTER_CUR_EVALUATED

    // PHASE_DISPATCH_AFTER_VALUE (5)
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_DISPATCH_AFTER_VALUE);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x23);
    write_u32_leb(&mut b, cg.cont_len);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x4B);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, PHASE_RESUME_CONT);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x0F);
    b.push(0x0B); // end PHASE_DISPATCH_AFTER_VALUE

    // PHASE_ERR_UNWIND (6)
    emit_unwind_pending(&mut b);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x23);
    write_u32_leb(&mut b, cg.cont_len);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x4D); // cont_len <=u base_cont_len
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    emit_pop_frame(&mut b);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, THUNK_STATE_UNFORCED as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    emit_unwind_pending(&mut b);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);

    b.push(0x0B); // end loop $sm
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}
pub(super) fn build_rt_ref_new(rt: RtFns) -> Vec<u8> {
    // param 0: init(i64) -> i64; local 1: ptr(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_MUTREF);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_ref_get(rt: RtFns) -> Vec<u8> {
    // param 0: r(i64) -> i64; local 1: p(i32), local 2: v(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x04);
    b.push(VALTYPE_I64);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_ref_set(rt: RtFns) -> Vec<u8> {
    // param 0: r(i64), param 1: val(i64) -> i64; local 2: p(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x0B);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_array_new(rt: RtFns) -> Vec<u8> {
    // param 0: len(i64), param 1: init(i64) -> i64
    // local 2: n(i32), 3: ptr(i32), 4: i(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // <= 0
    b.push(0x04);
    b.push(VALTYPE_I32);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x0B);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_MUTARRAY);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4A); // i32.gt_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48); // i32.lt_s
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_array_get(rt: RtFns) -> Vec<u8> {
    // param 0: arr(i64), param 1: idx(i64) -> i64
    // local 2: p(i32), local 3: val(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // lt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A); // ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_array_set(rt: RtFns) -> Vec<u8> {
    // param 0: arr(i64), 1: idx(i64), 2: val(i64) -> i64
    // local 3: p(i32), 4: slot(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.drop);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_bytes_new(rt: RtFns) -> Vec<u8> {
    // param 0: len(i64) -> i64
    // local 1: n(i32), 2: alloc_sz(i32), 3: ptr(i32), 4: off(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57);
    b.push(0x04);
    b.push(VALTYPE_I32);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x0B);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, !7);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_BYTEARRAY);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);

    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x48);
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_bytes_set() -> Vec<u8> {
    // param 0: b(i64), 1: idx(i64), 2: val(i64) -> i64; local 3: p(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53);
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x5A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_bytes_copy() -> Vec<u8> {
    // params: 0: dst(i64), 1: dst_off(i64), 2: src(i64), 3: src_off(i64), 4: len(i64) -> i64
    // locals: 5: dp(i32), 6: sp(i32), 7: dlen(i64), 8: slen(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    // dp = i32.wrap(dst); sp = i32.wrap(src)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    b.push(0x45); // dp == 0

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    b.push(0x45); // sp == 0
    b.push(0x72); // i32.or

    // len <= 0 || dst_off < 0 || src_off < 0
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x53); // len < 1 (i.e. len <= 0)
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // dst_off < 0
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // src_off < 0
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // dlen = i64.extend_i32_u(i32.load(dp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 7);

    // dst_off > dlen || len > dlen - dst_off
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // slen = i64.extend_i32_u(i32.load(sp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 8);

    // src_off > slen || len > slen - src_off
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // memory.copy(dp + 16 + i32(dst_off), sp + 16 + i32(src_off), i32(len))
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0xA7);

    b.push(0xFC);
    b.push(0x0A);
    b.push(0x00);
    b.push(0x00);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_bytes_set_u32() -> Vec<u8> {
    // param 0: b(i64), 1: word_idx(i64), 2: val(i64) -> i64; local 3: p(i32), 4: byte_len(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // p = i32.wrap(b); if p == 0 || word_idx < 0 || word_idx >=_u 0x4000_0000 -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0x4000_0000);
    b.push(0x59); // i64.ge_u
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // byte_len = i64.extend_i32_u(i32.load(p, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // if (word_idx << 2) + 4 >_u byte_len -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 2);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 4);
    b.push(0x7C); // i64.add
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x56); // i64.gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // i32.store(align=0, offset=16) at p + (i32(word_idx) << 2)
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7); // i32.wrap_i64
    b.push(0x36); // i32.store
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_bytes_fill() -> Vec<u8> {
    // param 0: dst(i64), 1: off(i64), 2: len(i64), 3: byte_val(i64) -> i64
    // local 4: dp(i32), 5: dlen(i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // dp = i32.wrap(dst); if dp == 0 || len <= 0 || off < 0 -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x45);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x53); // len < 1 (len <= 0)
    b.push(0x72);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // off < 0
    b.push(0x72);

    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // dlen = i64.extend_i32_u(i32.load(dp, offset=8))
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    // if off > dlen || len > dlen - off -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x55); // i64.gt_s
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x7D); // i64.sub
    b.push(0x55); // i64.gt_s
    b.push(0x72);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // memory.fill(dp + 16 + i32(off), i32(byte_val), i32(len))
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x6A);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0xA7);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);

    b.push(0xFC);
    b.push(0x0B);
    b.push(0x00);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_char_to_str(rt: RtFns) -> Vec<u8> {
    // param 0: cp (i64) -> i64
    // local 1: ptr (i32), local 2: c (i32), local 3: len (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    // Replace invalid scalar values (< 0, > 0x10FFFF, or surrogate 0xD800..=0xDFFF) with 0xFFFD
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0x10_FFFF);
    b.push(0x56); // i64.gt_u (handles negative as well!)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0xD800);
    b.push(0x5A); // i64.ge_u
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0xDFFF);
    b.push(0x58); // i64.le_u
    b.push(0x71);
    b.push(0x72); // invalid
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0xFFFD);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);

    // alloc 24 bytes: [0: rc=1, 4: TAG_STRING, 8: len, 12: 0, 16: 0i64]
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);

    // Encode UTF-8
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7F);
    b.push(0x4D); // <= 0x7F
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x05);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x7FF);
    b.push(0x4D);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xC0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x05);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0xFFFF);
    b.push(0x4D);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 3);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 12);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xE0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 18);
    b.push(0x05);

    b.push(0x41);
    write_i32_leb(&mut b, 4);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 18);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0xF0);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 12);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 17);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 6);
    b.push(0x76);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 18);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0x3F);
    b.push(0x71);
    b.push(0x41);
    write_i32_leb(&mut b, 0x80);
    b.push(0x72);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 19);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_int_to_str(rt: RtFns) -> Vec<u8> {
    // param 0: n (i64) -> i64
    // local 1: ptr (i32), local 2: len (i32), local 3: is_neg (i32), local 4: idx (i32),
    // local 5: u (i64), local 6: tmp (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x7D);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0B);

    // Count decimal digits
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x80); // i64.div_u
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x52);
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    // alloc 40 bytes (16 header + 24 payload zeroed)
    b.push(0x41);
    write_i32_leb(&mut b, 40);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    for off in [16u32, 24, 32] {
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x37);
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, off);
    }

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 45); // '-'
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x0B);

    // Write digits backwards
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x82); // rem_u
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(&mut b, 48);
    b.push(0x6A);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x42);
    write_i64_leb(&mut b, 10);
    b.push(0x80);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x4E); // idx >= is_neg
    b.push(0x0D);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_str_slice(rt: RtFns) -> Vec<u8> {
    // param 0: s (i64), param 1: start (i64), param 2: req_len (i64) -> i64
    // local 3: sp(i32), 4: slen(i32), 5: st(i32), 6: ln(i32), 7: out(i32), 8: i(i32), 9: alloc_sz(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 7);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 4);
    b.push(0x0B);

    // clamp start -> st (local 5)
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // start <= 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0xAD);
    b.push(0x59); // start >= slen
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0B);
    b.push(0x0B);

    // clamp len -> ln (local 6) against (slen - st)
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6B);
    b.push(0x21);
    write_u32_leb(&mut b, 6); // max = slen - st
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x57); // req_len <= 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x05);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x53); // req_len < max
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x0B);
    b.push(0x0B);

    // alloc_sz = 16 + ((ln + 7) & !7)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, !7);
    b.push(0x71);
    b.push(0x6A);
    b.push(0x22);
    write_u32_leb(&mut b, 9);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 7);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    // zero tail pad word at [out + alloc_sz - 8] if alloc_sz > 16
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x4A);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 9);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6B);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x3A);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 8);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 8);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 7);
    b.push(0xAD);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_append(rt: RtFns) -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64
    // local 2: lp (i32), local 3: rp (i32), local 4: len1 (i32), local 5: len2 (i32),
    // local 6: out (i32), local 7: i (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I32);

    // lp = i32.wrap(lhs), rp = i32.wrap(rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45); // lp == 0 -> return rhs
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // Check tag at lp+4
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x22);
    write_u32_leb(&mut b, 4); // reuse local 4 briefly as tag
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x46); // tag == TAG_STRING
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // String append: len1 = [lp+8], len2 = (rp != 0 ? [rp+8] : 0)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(0x7F); // returns i32
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    // out = rt_alloc(16 + len1 + len2)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // header: rc=1, tag=TAG_STRING, len=len1+len2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);

    // copy len1 bytes from lp+16 to out+16
    emit_byte_copy_loop(&mut b, 2, 6, 4, 16, 7);
    // copy len2 bytes from rp+16 to out+16+len1
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 4); // dst_base = out + len1
    emit_byte_copy_loop(&mut b, 3, 4, 5, 16, 7);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0F); // return out
    b.push(0x0B); // end if TAG_STRING

    // List append: if tag == 0 (Nil) -> return rhs
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x45); // tag == 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    // Cons(hd, tl): new Cons(hd, rt_append(tl, rhs))
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // rc = 1, tag = 1, arity = 2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    // field 0 = [lp+16]
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    // field 1 = rt_append([lp+24], rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.append);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn emit_byte_copy_loop(
    b: &mut Vec<u8>,
    src_local: u32,
    dst_local: u32,
    len_local: u32,
    offset: u32,
    idx_local: u32,
) {
    // i = 0
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY); // block $done
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY); // loop $lp
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x4F); // i32.ge_u
    b.push(0x0D);
    write_u32_leb(b, 1); // br_if $done
    // dst[offset + i] = src[offset + i]
    b.push(0x20);
    write_u32_leb(b, dst_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, src_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x2D); // i32.load8_u
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    b.push(0x3A); // i32.store8
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    // i += 1
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x0C);
    write_u32_leb(b, 0); // br $lp
    b.push(0x0B); // end loop
    b.push(0x0B); // end block
}

pub(super) fn build_rt_str_eq() -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64 (0 or 1)
    // local 2: lp, local 3: rp, local 4: len, local 5: i
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);

    // if lhs == rhs -> return 1
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x51); // i64.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // len = [lp+8]; if [rp+8] != len -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // compare bytes
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_apply1(
    has_table: bool,
    ty_adapter: u32,
    rt: RtFns,
    force_fn: Option<u32>,
) -> Vec<u8> {
    build_rt_apply1_impl(has_table, false, ty_adapter, rt, force_fn, false)
}

pub(super) fn build_rt_apply1_step(
    has_table: bool,
    has_bounces: bool,
    ty_adapter: u32,
    rt: RtFns,
    force_fn: Option<u32>,
) -> Vec<u8> {
    build_rt_apply1_impl(has_table, has_bounces, ty_adapter, rt, force_fn, true)
}

fn emit_wrap_tramp_done(b: &mut Vec<u8>, rt: RtFns, val_local: u32, ptr_local: u32) {
    // Allocate 24-byte TAG_TRAMP_DONE constructor holding val_local, leave i64 ptr on stack.
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x10);
    write_u32_leb(b, rt.alloc);
    b.push(0x22);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // rc = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, TAG_TRAMP_DONE as i32);
    b.push(0x36); // tag = TAG_TRAMP_DONE
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // arity = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x36); // ptr_mask = 0
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, val_local);
    b.push(0x37); // field 0 = val
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0xAD); // i64.extend_i32_u
}

pub(super) fn build_rt_apply1_impl(
    has_table: bool,
    has_bounces: bool,
    ty_adapter: u32,
    rt: RtFns,
    force_fn: Option<u32>,
    is_step: bool,
) -> Vec<u8> {
    // param 0: clo (i64), param 1: arg (i64) -> i64
    // closure layout: [0: rc, 4: TAG_CLOSURE, 8: cap_count, 12: total_arity, 16: fn_id(i32), 20: step_fn_id(i32), 24+: caps(i64)]
    // locals: 2(ptr:i32), 3(cap_count:i32), 4(total_arity:i32), 5(new_ptr:i32), 6(i:i32), 7(step_or_done:i32), 8(tmp_val:i64)
    let mut b = Vec::new();
    if is_step {
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 6);
        b.push(VALTYPE_I32);
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I64);
    } else {
        write_u32_leb(&mut b, 1);
        write_u32_leb(&mut b, 5);
        b.push(VALTYPE_I32);
    }

    if !has_table {
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        if is_step {
            b.push(0x21);
            write_u32_leb(&mut b, 8);
            emit_wrap_tramp_done(&mut b, rt, 8, 7);
        }
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0F);
    b.push(0x0B);

    if let Some(force_idx) = force_fn {
        // If closure pointer points to a TAG_THUNK, force it before reading closure metadata.
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4F); // ptr >= DATA_BASE (i32.ge_u)
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71); // ptr & 7
        b.push(0x45); // == 0
        b.push(0x71); // &&
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x3F);
        b.push(0x00); // memory.size
        b.push(0x41);
        write_i32_leb(&mut b, 16);
        b.push(0x74); // << 16
        b.push(0x41);
        write_i32_leb(&mut b, 32);
        b.push(0x6B); // (memory.size << 16) - 32
        b.push(0x4D); // ptr <= mem_bytes - 32 (i32.le_u)
        b.push(0x71);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_THUNK as i32);
        b.push(0x46); // tag == TAG_THUNK
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x10);
        write_u32_leb(&mut b, force_idx);
        b.push(0x22);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x45);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        if is_step {
            b.push(0x21);
            write_u32_leb(&mut b, 8);
            emit_wrap_tramp_done(&mut b, rt, 8, 7);
        }
        b.push(0x0F);
        b.push(0x0B);
        b.push(0x0B);
        b.push(0x0B);
    }

    // cap_count = [ptr+8], total_arity = [ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // if cap_count + 1 >= total_arity -> call_indirect
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F); // i32.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if is_step {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 20); // step_fn_id
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4E); // i32.ge_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        let _ = has_bounces;
        b.push(0x41);
        write_i32_leb(&mut b, 0x3FFF_FFFF);
        b.push(0x71); // i32.and
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
        b.push(0x0F);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0); // table 0
        b.push(0x0F);
    }
    b.push(0x0B);

    // Partial application: allocate new closure with 32 + (cap_count + 1) * 8 bytes
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    // rc = 1, tag = TAG_CLOSURE, cap_count + 1, total_arity, fn_id, step_fn_id
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_CLOSURE);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    // copy step_fn_id at offset 20
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);

    // copy cap_count i64 fields from ptr+32 to new_ptr+32
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    // dup copied capture: rt.dup([new_ptr + 32 + i*8])
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // new_ptr[32 + cap_count*8] = arg
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 32);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.dup);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xAD);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0B);
    b
}

pub(super) fn build_closure_adapter(target_fn_idx: u32, arity: usize) -> Vec<u8> {
    // param 0: clo_ptr (i32), param 1: last_arg (i64) -> i64
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0); // 0 extra locals
    for i in 0..arity.saturating_sub(1) {
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x29); // i64.load
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, (32 + i * 8) as u32);
    }
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    b.push(0x0B);
    b
}

pub(super) fn build_bounce_adapter(target_fn_idx: u32, arity: usize) -> Vec<u8> {
    // param 0: bounce_ptr (i32) -> i64
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0); // 0 extra locals
    for i in 0..arity {
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x29); // i64.load
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, (24 + i * 8) as u32);
    }
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_list_length() -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: count (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if ptr == 0 || tag == 0 -> break
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    // count += 1; ptr = i32.wrap([ptr+24])
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7C);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_list_reverse(rt: RtFns) -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: node (i32), local 3: acc (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // acc = Nil (alloc tag 0, arity 0)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // node = rt_alloc(32), rc=1, tag=1, arity=2, f0=[ptr+16], f1=acc
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x0B);
    b
}

pub(super) fn build_rt_list_range(rt: RtFns) -> Vec<u8> {
    // param 0: a (i64), param 1: b (i64) -> i64
    // local 2: node (i32), local 3: cur (i64), local 4: acc (i64), local 5: box_ptr (i32), local 6: boxed_val (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 4);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // acc = Nil
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur = b
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if cur < a -> break
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // boxed_val = ((cur << 1) >> 1 == cur) ? ((cur << 1) | 1) : alloc_boxed_i64(cur)
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x87); // i64.shr_s
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x51); // i64.eq
    b.push(0x04);
    b.push(VALTYPE_I64);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x86); // i64.shl
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x84); // i64.or
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_BOXED_I64 as i32);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(&mut b, 6);

    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur -= 1
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7D);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x0B);
    b
}
