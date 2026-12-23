use super::*;

#[derive(Clone, Copy)]
pub(super) struct WasmFuncMeta {
    pub(super) wasm_idx: u32,
    pub(super) arity: usize,
    pub(super) adapter_idx: Option<u32>,
    pub(super) bounce_adapter_idx: Option<u32>,
    pub(super) thunk_table_idx: Option<u32>,
    pub(super) step_id: i32,
}

pub(super) struct WasmFuncLookup<'a> {
    pub(super) syms: RefSymTable<'a>,
    pub(super) meta: Vec<WasmFuncMeta>,
}

impl<'a> WasmFuncLookup<'a> {
    #[inline]
    pub(super) fn get(&self, name: &str) -> Option<WasmFuncMeta> {
        self.syms.get(name).map(|id| self.meta[id.as_usize()])
    }
}

pub(super) struct WasmEmitEnv<'a> {
    pub(super) direct_control_flow: bool,
    pub(super) is_mt: bool,
    pub(super) fn_lookup: &'a WasmFuncLookup<'a>,
    pub(super) string_addrs: &'a SymMap<i32>,
    pub(super) bigint_addrs: &'a BTreeMap<(bool, Vec<u64>), i32>,
    pub(super) closure_addrs: &'a SymMap<i32>,
    pub(super) caf_addrs: &'a SymMap<WasmCafCell>,
    pub(super) host_import_indices: &'a BTreeMap<(String, String), u32>,
    pub(super) opaque_type_ids: &'a BTreeMap<String, u32>,
    pub(super) default_host_module: &'a str,
    pub(super) rt: RtFns,
    pub(super) extra_rt: ExtraRtFns,
    pub(super) ty_bounce_adapter: u32,
    pub(super) tail_mode: TailCallMode,
    pub(super) metering_active: bool,
    pub(super) trap_on_error: bool,
    pub(super) exc_active_gl: Option<u32>,
    pub(super) exc_val_gl: Option<u32>,
    pub(super) gl_local_sp: Option<u32>,
    pub(super) cont_globals: Option<ThunkContGlobals>,
    pub(super) heap_init: i32,
}

struct EmitCtx<'a> {
    const_ints: Vec<Option<i64>>,
    is_mt: bool,
    pub(super) fn_lookup: &'a WasmFuncLookup<'a>,
    string_addrs: &'a SymMap<i32>,
    bigint_addrs: &'a BTreeMap<(bool, Vec<u64>), i32>,
    closure_addrs: &'a SymMap<i32>,
    caf_addrs: &'a SymMap<WasmCafCell>,
    host_import_indices: &'a BTreeMap<(String, String), u32>,
    opaque_type_ids: &'a BTreeMap<String, u32>,
    default_host_module: &'a str,
    pub(super) rt: RtFns,
    extra_rt: ExtraRtFns,
    ty_bounce_adapter: u32,
    pub(super) tail_mode: TailCallMode,
    metering_active: bool,
    /// Fuel for leaving each block.
    edge_fuel: Vec<u64>,
    trap_on_error: bool,
    exc_active_gl: Option<u32>,
    exc_val_gl: Option<u32>,
    gl_local_sp: Option<u32>,
    cont_globals: Option<ThunkContGlobals>,
    local_sp_save: Option<u32>,
    local_base: Option<u32>,
    local_alloc_offsets: BTreeMap<VReg, i32>,
    vreg_types: &'a [ValType],
    vreg_to_local: Vec<u32>,
    pc_local: u32,
    tmp_i32_local: u32,
    tmp_i64_base: u32,
    tmp_v128_base: u32,
    heap_init: i32,
    /// Whether `Dup` and `Drop` of a `SmallInt` test for an immediate before the call.
    inline_small_int_test: bool,
}

/// The most locals times inline tests of `SmallInt` `Dup` and `Drop` in one function. Both
/// compilers of V8 keep a state of every local for every branch (about 27 bytes per local and
/// branch), so a large function would take gigabytes. Above the limit, only the runtime tests
/// the value.
const MAX_LOCALS_TIMES_SMALL_INT_TESTS: usize = 1 << 20;

/// The most registers times branches in a function that gives each register a local of its own.
/// Both compilers of V8 keep a state of every local for every branch, so larger functions share
/// locals (root ADR 0228).
const MAX_REGS_TIMES_BRANCHES: usize = 1 << 20;

/// Whether registers share locals. Counts the blocks, and the `Dup` and `Drop` that may test
/// for an immediate, whether or not `inline_small_int_test` removes the test.
fn shares_locals(func: &SsaFunc) -> bool {
    let tests = func
        .blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter(|inst| {
            matches!(inst, SsaInst::Dup { src } | SsaInst::Drop { src }
                if func.vreg_types.get(*src).is_none_or(|t| t.may_be_heap_ptr()
                    && !matches!(t, ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque)))
        })
        .count();
    func.num_vregs.saturating_mul(func.blocks.len() + tests) > MAX_REGS_TIMES_BRANCHES
}

/// Stops when a register may be read before it is defined. Sharing would change what it reads;
/// a release build gives it a local of its own instead (root ADR 0228).
#[cfg(debug_assertions)]
fn check_definitions(func: &SsaFunc) {
    #[cfg(test)]
    if tests::ALLOW_UNDEFINED_READS.get() {
        return;
    }
    let undefined = mimoid_ir::mssa::undefined_reads(func);
    assert!(
        undefined.is_empty(),
        "{}: registers {undefined:?} are read before they are defined",
        func.name
    );
}

fn small_int_rc_count(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter(|inst| {
            matches!(inst, SsaInst::Dup { src } | SsaInst::Drop { src }
                if func.vreg_types.get(*src) == Some(&ValType::SmallInt))
        })
        .count()
}

/// Whether `Dup` and `Drop` of a value of the type call the runtime without a test.
fn calls_rc_directly(ctx: &EmitCtx<'_>, ty: Option<ValType>) -> bool {
    match ty {
        Some(ValType::HeapPtr | ValType::Bytes | ValType::HostOpaque) => true,
        Some(ValType::SmallInt) => !ctx.inline_small_int_test,
        _ => false,
    }
}

impl<'a> EmitCtx<'a> {
    #[inline]
    fn local_of(&self, v: VReg) -> u32 {
        self.vreg_to_local[v]
    }
}

/// `likely_if` receives the offset in the body of an `if` that is nearly always taken.
pub(super) fn build_ssa_func_body(
    func: &SsaFunc,
    env: &WasmEmitEnv<'_>,
    likely_if: &mut Option<usize>,
) -> Result<Vec<u8>, LowerError> {
    #[cfg(debug_assertions)]
    check_definitions(func);
    let mut vreg_to_local = vec![u32::MAX; func.num_vregs];
    let mut next_local = 0u32;
    for &p in &func.params {
        if p >= vreg_to_local.len() {
            vreg_to_local.resize(p + 1, u32::MAX);
        }
        vreg_to_local[p] = next_local;
        next_local += 1;
    }
    let non_param_start = next_local;
    let is_simd: Vec<bool> = (0..func.num_vregs)
        .map(|v| {
            matches!(
                func.vreg_types.get(v),
                Some(ValType::Simd128 | ValType::Simd256)
            )
        })
        .collect();
    let simd_vregs: Vec<VReg> = (0..func.num_vregs)
        .filter(|&v| is_simd[v] && vreg_to_local[v] == u32::MAX)
        .collect();
    if shares_locals(func) {
        next_local = mimoid_ir::mssa::share_locals(func, &mut vreg_to_local, &is_simd, next_local);
    } else {
        for (slot, is_simd) in vreg_to_local.iter_mut().zip(&is_simd) {
            if *slot == u32::MAX && !is_simd {
                *slot = next_local;
                next_local += 1;
            }
        }
    }
    let extra_i64_temps = max_block_arg_count(func).max(2) as u32;
    let tmp_i64_base = next_local;
    next_local += extra_i64_temps;
    let i64_locals_count = next_local - non_param_start;

    let pc_local = next_local;
    let tmp_i32_local = next_local + 1;

    let mut local_alloc_offsets = BTreeMap::new();
    let mut total_local_bytes: i32 = 0;
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocCon {
                dst,
                fields,
                is_local: true,
                ..
            } = inst
            {
                let sz = 16 + (fields.len() as i32) * 8;
                local_alloc_offsets.insert(*dst, total_local_bytes);
                total_local_bytes += sz;
            }
        }
    }
    let has_locals = !local_alloc_offsets.is_empty() && env.gl_local_sp.is_some();
    let (local_sp_save, local_base, i32_locals_count) = if has_locals {
        (Some(next_local + 2), Some(next_local + 3), 4u32)
    } else {
        (None, None, 2u32)
    };
    let v128_start = next_local + i32_locals_count;
    for (idx, v) in simd_vregs.iter().enumerate() {
        vreg_to_local[*v] = v128_start + idx as u32;
    }
    let extra_v128_temps = if simd_vregs.is_empty() {
        0
    } else {
        max_block_arg_count(func).max(1) as u32
    };
    let tmp_v128_base = v128_start + simd_vregs.len() as u32;
    let v128_locals_count = simd_vregs.len() as u32 + extra_v128_temps;

    let ctx = EmitCtx {
        const_ints: const_int_regs(func),
        edge_fuel: mimoid_ir::mssa::block_edge_fuel(func, mimoid_ir::MeteringMode::Aggregated),
        is_mt: env.is_mt,
        fn_lookup: env.fn_lookup,
        string_addrs: env.string_addrs,
        bigint_addrs: env.bigint_addrs,
        closure_addrs: env.closure_addrs,
        caf_addrs: env.caf_addrs,
        host_import_indices: env.host_import_indices,
        opaque_type_ids: env.opaque_type_ids,
        default_host_module: env.default_host_module,
        rt: env.rt,
        extra_rt: env.extra_rt,
        ty_bounce_adapter: env.ty_bounce_adapter,
        tail_mode: env.tail_mode,
        metering_active: env.metering_active,
        trap_on_error: env.trap_on_error,
        exc_active_gl: env.exc_active_gl,
        exc_val_gl: env.exc_val_gl,
        gl_local_sp: env.gl_local_sp,
        cont_globals: env.cont_globals,
        local_sp_save,
        local_base,
        local_alloc_offsets,
        vreg_types: &func.vreg_types,
        vreg_to_local,
        pc_local,
        tmp_i32_local,
        tmp_i64_base,
        tmp_v128_base,
        heap_init: env.heap_init,
        inline_small_int_test: small_int_rc_count(func).saturating_mul(next_local as usize)
            <= MAX_LOCALS_TIMES_SMALL_INT_TESTS,
    };

    let mut b = Vec::new();
    write_u32_leb(&mut b, if v128_locals_count > 0 { 3 } else { 2 });
    write_u32_leb(&mut b, i64_locals_count);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, i32_locals_count);
    b.push(VALTYPE_I32);
    if v128_locals_count > 0 {
        write_u32_leb(&mut b, v128_locals_count);
        b.push(VALTYPE_V128);
    }

    if let (Some(gl_sp), Some(sp_save), Some(lbase)) = (env.gl_local_sp, local_sp_save, local_base)
    {
        // sp_save = global.get $local_sp
        b.push(0x23);
        write_u32_leb(&mut b, gl_sp);
        b.push(0x22);
        write_u32_leb(&mut b, sp_save);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x6A); // i32.add
        b.push(0x41);
        write_i32_leb(&mut b, DATA_BASE);
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, sp_save);
        b.push(0x22);
        write_u32_leb(&mut b, lbase);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x6A);
        b.push(0x24);
        write_u32_leb(&mut b, gl_sp);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, total_local_bytes);
        b.push(0x10);
        write_u32_leb(&mut b, env.rt.alloc);
        b.push(0x21);
        write_u32_leb(&mut b, lbase);
        b.push(0x0B);
    }

    if let Some(consume_fn) = env.extra_rt.consume_fuel {
        b.push(0x42);
        write_i64_leb(&mut b, 1);
        b.push(0x10);
        write_u32_leb(&mut b, consume_fn);
    }

    if func.blocks.len() == 1
        && !matches!(
            func.blocks[0].term,
            SsaTerm::Br { .. } | SsaTerm::CondBr { .. }
        )
    {
        for inst in &func.blocks[0].insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        emit_term(&ctx, &mut b, func, 0, &func.blocks[0].term, None)?;
        b.push(0x0B);
        return Ok(b);
    }

    if env.direct_control_flow && emit_structured_control_flow(&ctx, &mut b, func, likely_if)? {
        b.push(0x0B);
        return Ok(b);
    }

    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, ctx.pc_local);

    let n = func.blocks.len();
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    for _ in 0..n {
        b.push(0x02);
        b.push(BLOCKTYPE_EMPTY);
    }
    b.push(0x20);
    write_u32_leb(&mut b, ctx.pc_local);
    b.push(0x0E);
    write_u32_leb(&mut b, n as u32);
    for idx in 0..n {
        write_u32_leb(&mut b, idx as u32);
    }
    write_u32_leb(&mut b, 0);

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        b.push(0x0B);
        for inst in &bb.insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        let loop_depth = (n - 1 - bb_idx) as u32;
        emit_term(&ctx, &mut b, func, bb_idx, &bb.term, Some(loop_depth))?;
    }
    b.push(0x0B);
    b.push(0x00);
    b.push(0x0B);
    Ok(b)
}

/// Direct emission for shapes whose complete CFG is recognized up front.
fn emit_structured_control_flow(
    ctx: &EmitCtx<'_>,
    bytes: &mut Vec<u8>,
    func: &SsaFunc,
    likely_if: &mut Option<usize>,
) -> Result<bool, LowerError> {
    let blocks = &func.blocks;
    let terminal =
        |id: BlockId| !matches!(blocks[id].term, SsaTerm::Br { .. } | SsaTerm::CondBr { .. });
    let emit_block = |out: &mut Vec<u8>, id: BlockId| -> Result<(), LowerError> {
        for inst in &blocks[id].insts {
            emit_inst(ctx, out, inst)?;
        }
        Ok(())
    };
    let emit_terminal =
        |out: &mut Vec<u8>, id: BlockId| emit_term(ctx, out, func, id, &blocks[id].term, None);
    let test = |out: &mut Vec<u8>, cond: VReg, invert: bool| {
        out.push(0x20); // local.get
        write_u32_leb(out, ctx.local_of(cond));
        out.push(0x50); // i64.eqz
        if !invert {
            out.push(0x45); // i32.eqz
        }
    };
    if let Some(vector) = VectorLoopShape::of(func) {
        return emit_vector_loop(ctx, bytes, func, &vector);
    }
    // A loop whose vector form is a function of its own: a long loop calls it.
    if blocks.len() == 6
        && let SsaTerm::CondBr {
            then_target: long,
            else_target: short,
            ..
        } = &blocks[0].term
        && *long != 0
        && *short != 0
        && calls_vector_loop(&blocks[*long])
        && let SsaTerm::Br {
            target: header,
            args: enter_args,
        } = &blocks[*short].term
        && let Some(scalar) = ScalarLoopShape::of(func, *header)
        && BTreeSet::from([0, *long, *short, scalar.header, scalar.body, scalar.exit]).len() == 6
    {
        // V8 inlines a function into a small caller only while few bytes come together.
        let once = read_once(func);
        emit_block(bytes, 0)?;
        keep_operands_on_stack(ctx, bytes, &blocks[0].insts, &once);
        emit_goes_to_directly(ctx, bytes, func, 0, *short, Some(&once));
        // Without the hint, V8 spills what the caller keeps in registers on the short path too.
        *likely_if = Some(bytes.len());
        bytes.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        emit_edge_args(ctx, bytes, func, *short, args_to(func, 0, *short));
        emit_block(bytes, *short)?;
        emit_edge_args_directly(ctx, bytes, func, *short, *header, enter_args, &once);
        emit_scalar_loop(ctx, bytes, func, &scalar, &LoopTests::Short(&once))?;
        bytes.push(0x0B);
        emit_edge_args(ctx, bytes, func, *long, args_to(func, 0, *long));
        emit_block(bytes, *long)?;
        // The result of the call is that of this function, whose body ends here.
        if let SsaTerm::Return { val } = blocks[*long].term
            && ctx.local_sp_save.is_none()
            && take_from_stack(ctx, bytes, &blocks[*long].insts, val, &once)
        {
            return Ok(true);
        }
        emit_terminal(bytes, *long)?;
        return Ok(true);
    }
    if let SsaTerm::CondBr {
        cond,
        then_target,
        then_args,
        else_target,
        else_args,
    } = &blocks[0].term
        && *then_target != 0
        && *else_target != 0
        && then_target != else_target
    {
        let left = *then_target;
        let right = *else_target;
        let join = match (&blocks[left].term, &blocks[right].term) {
            (SsaTerm::Br { target: a, .. }, SsaTerm::Br { target: b, .. })
                if blocks.len() == 4 && a == b && ![0, left, right].contains(a) && terminal(*a) =>
            {
                Some(*a)
            }
            _ if blocks.len() == 3 && terminal(left) && terminal(right) => None,
            _ => return Ok(false),
        };
        emit_block(bytes, 0)?;
        test(bytes, *cond, false);
        bytes.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        for (arm_index, (id, args)) in [(left, then_args), (right, else_args)]
            .into_iter()
            .enumerate()
        {
            if arm_index == 1 {
                bytes.push(0x05); // else
            }
            emit_edge_args(ctx, bytes, func, id, args);
            emit_block(bytes, id)?;
            if let SsaTerm::Br { target, args } = &blocks[id].term {
                emit_edge_args(ctx, bytes, func, *target, args);
            } else {
                emit_terminal(bytes, id)?;
            }
        }
        bytes.push(0x0B);
        if let Some(join) = join {
            emit_block(bytes, join)?;
            emit_terminal(bytes, join)?;
        } else {
            bytes.push(0x00); // both arms terminate
        }
        return Ok(true);
    }
    if blocks.len() == 4
        && let SsaTerm::Br {
            target: header,
            args: enter_args,
        } = &blocks[0].term
        && let Some(scalar) = ScalarLoopShape::of(func, *header)
    {
        emit_block(bytes, 0)?;
        emit_edge_args(ctx, bytes, func, *header, enter_args);
        emit_scalar_loop(ctx, bytes, func, &scalar, &LoopTests::Local)?;
        return Ok(true);
    }
    Ok(false)
}

/// Blocks `header -> body -> header` that leave through a terminal `exit`.
fn calls_vector_loop(bb: &mimoid_ir::mssa::SsaBlock) -> bool {
    let callee = match (bb.insts.as_slice(), &bb.term) {
        ([], SsaTerm::TailCall { func, .. }) => func,
        ([SsaInst::Call { func, .. }, ..], SsaTerm::Return { .. }) => func,
        _ => return false,
    };
    callee.starts_with(mimoid_ir::mssa::VECTOR_LOOP_PREFIX)
}

struct ScalarLoopShape {
    header: BlockId,
    body: BlockId,
    exit: BlockId,
}

impl ScalarLoopShape {
    fn of(func: &SsaFunc, header: BlockId) -> Option<Self> {
        let blocks = &func.blocks;
        let SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } = blocks[header].term
        else {
            return None;
        };
        if header == 0
            || [0, header].contains(&then_target)
            || [0, header].contains(&else_target)
            || then_target == else_target
        {
            return None;
        }
        let returns = |id: BlockId| matches!(&blocks[id].term, SsaTerm::Br { target, .. } if *target == header);
        let terminal =
            |id: BlockId| !matches!(blocks[id].term, SsaTerm::Br { .. } | SsaTerm::CondBr { .. });
        let (body, exit) = if returns(then_target) && terminal(else_target) {
            (then_target, else_target)
        } else if returns(else_target) && terminal(then_target) {
            (else_target, then_target)
        } else {
            return None;
        };
        Some(Self { header, body, exit })
    }
}

fn emit_structured_insts(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    id: BlockId,
) -> Result<(), LowerError> {
    for inst in &func.blocks[id].insts {
        emit_inst(ctx, out, inst)?;
    }
    Ok(())
}

/// Pushes whether control goes to `target` when `id` ends in a two-way branch.
fn emit_goes_to(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    id: BlockId,
    target: BlockId,
) {
    let SsaTerm::CondBr {
        cond, then_target, ..
    } = &func.blocks[id].term
    else {
        unreachable!("checked by the shape")
    };
    out.push(0x20); // local.get
    write_u32_leb(out, ctx.local_of(*cond));
    out.push(0x50); // i64.eqz
    if *then_target == target {
        out.push(0x45); // i32.eqz
    }
}

/// `emit_goes_to` right after the instructions of `id`. A comparison that ends them is tested as
/// it is, without going through its 64-bit local, which engines do not fold. With `once`, that
/// local is not even set when nothing else reads it.
fn emit_goes_to_directly(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    id: BlockId,
    target: BlockId,
    once: Option<&[bool]>,
) {
    let SsaTerm::CondBr {
        cond, then_target, ..
    } = &func.blocks[id].term
    else {
        unreachable!("checked by the shape")
    };
    let mut keep = vec![0xAC, 0x21]; // i64.extend_i32_s; local.set
    write_u32_leb(&mut keep, ctx.local_of(*cond));
    let compares = matches!(
        func.blocks[id].insts.last(),
        Some(SsaInst::BinOp {
            dst,
            op: PrimOp::Eq | PrimOp::Ne | PrimOp::Lt | PrimOp::Le | PrimOp::Gt | PrimOp::Ge,
            ..
        }) if dst == cond
    );
    if !compares || !out.ends_with(&keep) {
        return emit_goes_to(ctx, out, func, id, target);
    }
    out.truncate(out.len() - keep.len());
    if !once.is_some_and(|once| once[*cond]) {
        out.push(0x22); // local.tee
        write_u32_leb(out, ctx.tmp_i32_local);
        out.extend_from_slice(&keep);
        out.push(0x20); // local.get
        write_u32_leb(out, ctx.tmp_i32_local);
    }
    if *then_target != target {
        out.push(0x45); // i32.eqz
    }
}

/// The registers of `func` that are read at exactly one place.
fn read_once(func: &SsaFunc) -> Vec<bool> {
    let mut reads = vec![0u32; func.num_vregs];
    for bb in &func.blocks {
        for inst in &bb.insts {
            mimoid_ir::mssa::for_each_inst_input(inst, |v| reads[v] += 1);
        }
        for v in mimoid_ir::mssa::term_inputs(&bb.term) {
            reads[v] += 1;
        }
    }
    reads.into_iter().map(|n| n == 1).collect()
}

/// Leaves `v` on the operand stack instead of in its local, right after `insts`. Returns false when
/// they do not compute it last or it is read elsewhere too.
fn take_from_stack(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    insts: &[SsaInst],
    v: VReg,
    once: &[bool],
) -> bool {
    let mut set = vec![0x21]; // local.set
    write_u32_leb(&mut set, ctx.local_of(v));
    let taken = once[v]
        && insts.last().and_then(mimoid_ir::mssa::inst_dst) == Some(v)
        && out.ends_with(&set);
    if taken {
        out.truncate(out.len() - set.len());
    }
    taken
}

/// Rewrites a comparison with a constant that ends `insts`, which have just been emitted, so that
/// its operands stay on the operand stack.
fn keep_operands_on_stack(ctx: &EmitCtx<'_>, out: &mut Vec<u8>, insts: &[SsaInst], once: &[bool]) {
    let [
        ..,
        computed,
        SsaInst::ConstInt { dst: limit, val },
        SsaInst::BinOp { dst, lhs, rhs, .. },
    ] = insts
    else {
        return;
    };
    if limit != rhs
        || mimoid_ir::mssa::inst_dst(computed) != Some(*lhs)
        || !once[*lhs]
        || !once[*rhs]
    {
        return;
    }
    let local = |bytes: &mut Vec<u8>, op: u8, v: VReg| {
        bytes.push(op);
        write_u32_leb(bytes, ctx.local_of(v));
    };
    let mut constant = vec![0x42]; // i64.const
    write_i64_leb(&mut constant, *val);
    let mut through_locals = Vec::new();
    local(&mut through_locals, 0x21, *lhs); // local.set
    through_locals.extend_from_slice(&constant);
    local(&mut through_locals, 0x21, *rhs);
    local(&mut through_locals, 0x20, *lhs); // local.get
    local(&mut through_locals, 0x20, *rhs);
    let mut set = Vec::new();
    local(&mut set, 0x21, *dst);
    // The comparison and `i64.extend_i32_s` take a byte each.
    let Some(end) = out.len().checked_sub(set.len() + 2) else {
        return;
    };
    if out.ends_with(&set) && out[end + 1] == 0xAC && out[..end].ends_with(&through_locals) {
        out.splice(end - through_locals.len()..end, constant);
    }
}

/// `emit_edge_args` right after the instructions of `id`, with the values on the operand stack
/// instead of in temporary locals.
fn emit_edge_args_directly(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    id: BlockId,
    target: BlockId,
    args: &[VReg],
    once: &[bool],
) {
    let moves: Vec<(VReg, VReg)> = func.blocks[target]
        .params
        .iter()
        .copied()
        .zip(args.iter().copied())
        .filter(|&(param, arg)| ctx.local_of(param) != ctx.local_of(arg))
        .collect();
    for (i, &(_, arg)) in moves.iter().enumerate() {
        if i > 0 || !take_from_stack(ctx, out, &func.blocks[id].insts, arg, once) {
            out.push(0x20); // local.get
            write_u32_leb(out, ctx.local_of(arg));
        }
    }
    for &(param, _) in moves.iter().rev() {
        out.push(0x21); // local.set
        write_u32_leb(out, ctx.local_of(param));
    }
}

fn args_to(func: &SsaFunc, id: BlockId, to: BlockId) -> &[VReg] {
    match &func.blocks[id].term {
        SsaTerm::Br { args, .. } => args,
        SsaTerm::CondBr {
            then_target,
            then_args,
            else_args,
            ..
        } => {
            if *then_target == to {
                then_args
            } else {
                else_args
            }
        }
        _ => unreachable!("checked by the shape"),
    }
}

/// How a scalar loop tests its condition and passes on its values.
enum LoopTests<'a> {
    /// Through locals.
    Local,
    /// A comparison goes to the branch as it is.
    Direct,
    /// In as few bytes as possible, given the registers that are read once.
    Short(&'a [bool]),
}

/// Emits the loop and its exit; the header parameters are already set.
fn emit_scalar_loop(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    shape: &ScalarLoopShape,
    tests: &LoopTests<'_>,
) -> Result<(), LowerError> {
    let &ScalarLoopShape { header, body, exit } = shape;
    out.extend_from_slice(&[0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]); // block; loop
    emit_structured_insts(ctx, out, func, header)?;
    match tests {
        LoopTests::Local => emit_goes_to(ctx, out, func, header, exit),
        LoopTests::Direct => emit_goes_to_directly(ctx, out, func, header, exit, None),
        LoopTests::Short(once) => {
            emit_goes_to_directly(ctx, out, func, header, exit, Some(once));
        }
    }
    let left = args_to(func, header, exit);
    if matches!(tests, LoopTests::Short(_)) && left.is_empty() {
        out.extend_from_slice(&[0x0D, 0x01]); // br_if outer block
    } else {
        out.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        emit_edge_args(ctx, out, func, exit, left);
        out.extend_from_slice(&[0x0C, 0x02, 0x0B]); // br outer block; end if
    }
    emit_edge_args(ctx, out, func, body, args_to(func, header, body));
    emit_structured_insts(ctx, out, func, body)?;
    let again = args_to(func, body, header);
    if let LoopTests::Short(once) = tests {
        emit_edge_args_directly(ctx, out, func, body, header, again, once);
    } else {
        emit_edge_args(ctx, out, func, header, again);
    }
    out.extend_from_slice(&[0x0C, 0x00, 0x0B, 0x0B]); // br loop; end loop; end block
    emit_structured_insts(ctx, out, func, exit)?;
    emit_term(ctx, out, func, exit, &func.blocks[exit].term, None)
}

/// The blocks `vectorize_loops_ssa` puts in front of a scalar loop.
struct VectorLoopShape {
    /// The block that checks what the vector loop relies on, when it relies on anything.
    guards: Option<BlockId>,
    /// Where failed checks go, on the way to the scalar loop.
    skip: BlockId,
    pre: BlockId,
    vector: BlockId,
    /// The block that stores and steps, when the elements are checked first.
    store: Option<BlockId>,
    /// The scalar loop header itself when there is nothing to reduce.
    leave: BlockId,
    scalar: ScalarLoopShape,
}

impl VectorLoopShape {
    fn of(func: &SsaFunc) -> Option<Self> {
        let blocks = &func.blocks;
        let two_way = |id: BlockId| match blocks[id].term {
            SsaTerm::CondBr {
                then_target,
                else_target,
                ..
            } => Some((then_target, else_target)),
            _ => None,
        };
        let (next, skip) = two_way(0)?;
        let SsaTerm::Br { target: header, .. } = blocks[skip].term else {
            return None;
        };
        let (guards, pre) = match two_way(next) {
            Some((pre, other)) if other == skip => (Some(next), pre),
            Some(_) => return None,
            None => (None, next),
        };
        let SsaTerm::Br { target: vector, .. } = blocks[pre].term else {
            return None;
        };
        let (next, leave) = two_way(vector)?;
        let store = (next != vector).then_some(next);
        if store.is_some_and(|s| two_way(s) != Some((vector, leave))) {
            return None;
        }
        if leave != header
            && !matches!(blocks[leave].term, SsaTerm::Br { target, .. } if target == header)
        {
            return None;
        }
        let scalar = ScalarLoopShape::of(func, header)?;
        let used = BTreeSet::from([
            0,
            guards.unwrap_or(pre),
            pre,
            vector,
            store.unwrap_or(vector),
            leave,
            header,
            scalar.body,
            scalar.exit,
            skip,
        ]);
        let roles = 7
            + usize::from(guards.is_some())
            + usize::from(store.is_some())
            + usize::from(leave != header);
        (used.len() == blocks.len() && blocks.len() == roles).then_some(Self {
            guards,
            skip,
            pre,
            vector,
            store,
            leave,
            scalar,
        })
    }
}

fn emit_vector_loop(
    ctx: &EmitCtx<'_>,
    out: &mut Vec<u8>,
    func: &SsaFunc,
    shape: &VectorLoopShape,
) -> Result<bool, LowerError> {
    let &VectorLoopShape {
        guards,
        skip,
        pre,
        vector,
        store,
        leave,
        ref scalar,
    } = shape;
    // block done; block skip
    out.extend_from_slice(&[0x02, BLOCKTYPE_EMPTY, 0x02, BLOCKTYPE_EMPTY]);
    let first = (0, guards.unwrap_or(pre));
    let second = guards.map(|guards| (guards, pre));
    for (id, next) in std::iter::once(first).chain(second) {
        emit_structured_insts(ctx, out, func, id)?;
        emit_goes_to_directly(ctx, out, func, id, skip, None);
        out.extend_from_slice(&[0x0D, 0x00]); // br_if skip
        emit_edge_args(ctx, out, func, next, args_to(func, id, next));
    }
    emit_structured_insts(ctx, out, func, pre)?;
    emit_edge_args(ctx, out, func, vector, args_to(func, pre, vector));
    out.extend_from_slice(&[0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]); // block; loop
    emit_structured_insts(ctx, out, func, vector)?;
    let latch = store.unwrap_or(vector);
    if let Some(store) = store {
        emit_goes_to_directly(ctx, out, func, vector, leave, None);
        out.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
        emit_edge_args(ctx, out, func, leave, args_to(func, vector, leave));
        out.extend_from_slice(&[0x0C, 0x02, 0x0B]); // br outer block; end if
        emit_edge_args(ctx, out, func, store, args_to(func, vector, store));
        emit_structured_insts(ctx, out, func, store)?;
    }
    emit_goes_to_directly(ctx, out, func, latch, vector, None);
    out.extend_from_slice(&[0x04, BLOCKTYPE_EMPTY]); // if
    emit_edge_args(ctx, out, func, vector, args_to(func, latch, vector));
    out.extend_from_slice(&[0x0C, 0x01, 0x0B]); // br loop; end if
    emit_edge_args(ctx, out, func, leave, args_to(func, latch, leave));
    out.extend_from_slice(&[0x0B, 0x0B]); // end loop; end block
    if leave != scalar.header {
        emit_structured_insts(ctx, out, func, leave)?;
        let args = args_to(func, leave, scalar.header);
        emit_edge_args(ctx, out, func, scalar.header, args);
    }
    out.extend_from_slice(&[0x0C, 0x01, 0x0B]); // br done; end skip
    emit_structured_insts(ctx, out, func, skip)?;
    let args = args_to(func, skip, scalar.header);
    emit_edge_args(ctx, out, func, scalar.header, args);
    out.push(0x0B); // end done
    emit_scalar_loop(ctx, out, func, scalar, &LoopTests::Direct)?;
    Ok(true)
}

use mimoid_ir::mssa::max_block_arg_count;

fn emit_apply_closure_seq(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    last_is_step: bool,
) {
    if args.is_empty() {
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(closure));
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(dst));
        return;
    }
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(closure));
    let last = args.len() - 1;
    for (idx, a) in args.iter().enumerate() {
        if idx > 0 {
            b.push(0x22); // local.tee dst (save prev closure)
            write_u32_leb(b, ctx.local_of(dst));
        }
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x10);
        write_u32_leb(
            b,
            if last_is_step && idx == last {
                ctx.rt.apply1_step
            } else {
                ctx.rt.apply1
            },
        );
        if idx > 0 {
            b.push(0x20); // local.get dst (prev closure)
            write_u32_leb(b, ctx.local_of(dst));
            b.push(0x10);
            write_u32_leb(b, ctx.rt.drop);
        }
    }
    b.push(0x21);
    write_u32_leb(b, ctx.local_of(dst));
}

fn exact_rt(ctx: &EmitCtx<'_>) -> Result<ExactRt, LowerError> {
    ctx.extra_rt
        .exact
        .ok_or_else(|| LowerError::new("missing exact-integer helpers"))
}

/// The address of the word `index` of `cell`, without the 16 bytes of the header.
fn push_word_addr(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, cell: VReg, index: VReg) {
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(cell));
    b.push(0xA7); // i32.wrap_i64
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(index));
    b.push(0xA7);
    b.push(0x41);
    write_i32_leb(b, 3);
    b.push(0x74); // i32.shl
    b.push(0x6A); // i32.add
}

fn emit_inst(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, inst: &SsaInst) -> Result<(), LowerError> {
    match inst {
        SsaInst::ConstInt { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, *val);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstBool { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, i64::from(*val));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::CafRef { dst, caf } => {
            let cell = ctx
                .caf_addrs
                .get(caf)
                .ok_or_else(|| LowerError::new(format!("missing CAF cell for '{caf}'")))?;
            if cell.lazy {
                emit_caf_cell_init_mt(b, cell);
            }
            b.push(0x42);
            write_i64_leb(b, i64::from(cell.addr));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstStr { dst, text } => {
            let addr = *ctx.string_addrs.get(text).expect("string literal address");
            b.push(0x42);
            write_i64_leb(b, addr as i64);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::HostOpaqueLit {
            dst,
            type_tag,
            handle,
        } => {
            let box_fn = ctx
                .extra_rt
                .box_opaque
                .ok_or_else(|| LowerError::new("missing box_opaque helper"))?;
            let tid = *ctx.opaque_type_ids.get(type_tag).unwrap_or(&0) as i32;
            b.push(0x41);
            write_i32_leb(b, tid);
            b.push(0x42);
            write_i64_leb(b, *handle as i64);
            b.push(0x10);
            write_u32_leb(b, box_fn);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BigIntLit { dst, neg, words } => {
            let mut trimmed = words.clone();
            while let Some(&0) = trimmed.last() {
                trimmed.pop();
            }
            let val = if let Some(imm) = small_int_imm_encoding(*neg, &trimmed) {
                imm
            } else {
                let key = (*neg, trimmed);
                ctx.bigint_addrs[&key] as i64
            };
            b.push(0x42);
            write_i64_leb(b, val);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstFloat { dst, bits } => {
            b.push(0x42);
            write_i64_leb(b, *bits as i64);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnOp { dst, op, arg } => {
            match op {
                PrimOp::Neg => {
                    b.push(0x42);
                    write_i64_leb(b, 0);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x7D);
                }
                PrimOp::BitNot => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, -1);
                    b.push(0x85); // i64.xor
                }
                PrimOp::FNeg | PrimOp::FSqrt | PrimOp::FAbs | PrimOp::FRound32 => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xBF); // f64.reinterpret_i64
                    match op {
                        PrimOp::FNeg => b.push(0x9A),
                        PrimOp::FAbs => b.push(0x99),
                        PrimOp::FSqrt => b.push(0x9F),
                        PrimOp::FRound32 => {
                            b.push(0xB6); // f32.demote_f64
                            b.push(0xBB); // f64.promote_f32
                        }
                        _ => unreachable!(),
                    }
                    b.push(0xBD); // i64.reinterpret_f64
                }
                // Floats are kept in `i64` locals, so the bits do not change.
                PrimOp::FloatToBits | PrimOp::BitsToFloat => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                }
                PrimOp::IntToFloat => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xB9); // f64.convert_i64_s
                    b.push(0xBD); // i64.reinterpret_f64
                }
                PrimOp::FloatToInt => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xBF); // f64.reinterpret_i64
                    b.extend_from_slice(&[0xFC, 0x06]); // i64.trunc_sat_f64_s (root ADR 0170)
                }
                PrimOp::StrLen | PrimOp::ArrayLen | PrimOp::BytesLen => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0x22);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x45); // == 0
                    b.push(0x04);
                    b.push(VALTYPE_I64);
                    b.push(0x42);
                    write_i64_leb(b, 0);
                    b.push(0x05);
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x28); // i32.load
                    write_u32_leb(b, 2);
                    write_u32_leb(b, 8);
                    b.push(0xAD); // i64.extend_i32_u
                    b.push(0x0B);
                }
                PrimOp::RefNew => {
                    let f = ctx
                        .extra_rt
                        .ref_new
                        .ok_or_else(|| LowerError::new("missing ref_new helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::RefGet => {
                    let f = ctx
                        .extra_rt
                        .ref_get
                        .ok_or_else(|| LowerError::new("missing ref_get helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::BytesNew => {
                    let f = ctx
                        .extra_rt
                        .bytes_new
                        .ok_or_else(|| LowerError::new("missing bytes_new helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::CharToStr => {
                    let f = ctx
                        .extra_rt
                        .char_to_str
                        .ok_or_else(|| LowerError::new("missing char_to_str helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::IntToStr => {
                    let f = ctx
                        .extra_rt
                        .int_to_str
                        .ok_or_else(|| LowerError::new("missing int_to_str helper"))?;
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, f);
                }
                PrimOp::ExactIsSmall => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                }
                PrimOp::ExactSmallVal => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x87); // i64.shr_s
                }
                PrimOp::ExactFromSmall => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x86); // i64.shl
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x84); // i64.or
                }
                PrimOp::ExactLen | PrimOp::ExactNeg => {
                    // The sign is the top bit of the length. The operand is never null here:
                    // a program does not go on after a failure.
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0x28); // i32.load
                    write_u32_leb(b, 2);
                    write_u32_leb(b, 8);
                    b.push(0x41);
                    if *op == PrimOp::ExactLen {
                        write_i32_leb(b, i32::MAX);
                        b.push(0x71); // i32.and
                    } else {
                        write_i32_leb(b, 31);
                        b.push(0x76); // i32.shr_u
                    }
                    b.push(0xAD); // i64.extend_i32_u
                }
                PrimOp::ExactIsNull => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x50); // i64.eqz
                    b.push(0xAD);
                }
                PrimOp::ExactNew => {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                    b.push(0x10);
                    write_u32_leb(b, exact_rt(ctx)?.new);
                }
                _ => return Err(LowerError::new("unsupported unary op")),
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::TriOp {
            dst,
            op,
            arg0,
            arg1,
            arg2,
        } => match op {
            PrimOp::StrSlice | PrimOp::ArraySet | PrimOp::BytesSet | PrimOp::BytesSetU32 => {
                let f = match op {
                    PrimOp::StrSlice => ctx
                        .extra_rt
                        .str_slice
                        .ok_or_else(|| LowerError::new("missing str_slice helper"))?,
                    PrimOp::ArraySet => ctx
                        .extra_rt
                        .array_set
                        .ok_or_else(|| LowerError::new("missing array_set helper"))?,
                    PrimOp::BytesSet => ctx
                        .extra_rt
                        .bytes_set
                        .ok_or_else(|| LowerError::new("missing bytes_set helper"))?,
                    PrimOp::BytesSetU32 => ctx
                        .extra_rt
                        .bytes_set_u32
                        .ok_or_else(|| LowerError::new("missing bytes_set_u32 helper"))?,
                    _ => unreachable!(),
                };
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg0));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg1));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg2));
                b.push(0x10);
                write_u32_leb(b, f);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            PrimOp::ExactSetWord => {
                push_word_addr(ctx, b, *arg0, *arg1);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg2));
                b.push(0x37); // i64.store
                write_u32_leb(b, 3);
                write_u32_leb(b, 16);
                // The library never uses the result.
            }
            PrimOp::ExactFinish => {
                for arg in [arg0, arg1, arg2] {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*arg));
                }
                b.push(0x10);
                write_u32_leb(b, exact_rt(ctx)?.finish);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => return Err(LowerError::new("unsupported ternary op")),
        },
        SsaInst::BytesCopy {
            dst,
            dst_bytes,
            dst_off,
            src_bytes,
            src_off,
            len,
        } => {
            let f = ctx
                .extra_rt
                .bytes_copy
                .ok_or_else(|| LowerError::new("missing bytes_copy helper"))?;
            for r in [*dst_bytes, *dst_off, *src_bytes, *src_off, *len] {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(r));
            }
            b.push(0x10);
            write_u32_leb(b, f);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BytesFill {
            dst,
            dst_bytes,
            off,
            len,
            byte_val,
        } => {
            let f = ctx
                .extra_rt
                .bytes_fill
                .ok_or_else(|| LowerError::new("missing bytes_fill helper"))?;
            for r in [*dst_bytes, *off, *len, *byte_val] {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(r));
            }
            b.push(0x10);
            write_u32_leb(b, f);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            if matches!(op, PrimOp::UDiv | PrimOp::UMod) {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x51); // i64.eq
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(if *op == PrimOp::UDiv { 0x80 } else { 0x82 });
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            // `i64.div_s` traps on a divisor of 0 and on `MIN / -1`, and `i64.rem_s` on 0; give
            // them the values of root ADR 0170 instead.
            if matches!(op, PrimOp::Div | PrimOp::Mod)
                && !matches!(ctx.const_ints.get(*rhs), Some(Some(d)) if *d != 0 && *d != -1)
            {
                let is_div = *op == PrimOp::Div;
                let get = |b: &mut Vec<u8>, v: VReg| {
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(v));
                };
                let constant = |b: &mut Vec<u8>, n: i64| {
                    b.push(0x42);
                    write_i64_leb(b, n);
                };
                get(b, *rhs);
                b.push(0x50); // i64.eqz
                b.extend_from_slice(&[0x04, VALTYPE_I64]);
                if is_div {
                    constant(b, 0);
                } else {
                    get(b, *lhs);
                }
                b.push(0x05);
                if is_div {
                    get(b, *rhs);
                    constant(b, -1);
                    b.push(0x51); // i64.eq
                    b.extend_from_slice(&[0x04, VALTYPE_I64]);
                    constant(b, 0);
                    get(b, *lhs);
                    b.push(0x7D); // i64.sub
                    b.push(0x05);
                }
                get(b, *lhs);
                get(b, *rhs);
                b.push(if is_div { 0x7F } else { 0x81 });
                if is_div {
                    b.push(0x0B);
                }
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if *op == PrimOp::BytesGetU32 {
                // If ba==0 || idx < 0 || idx >=_u 0x4000_0000 || (idx << 2) + 4 >_u [ba+8] -> 0 else u32[ba+16+idx*4]
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0xA7);
                b.push(0x22);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x45);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x53); // idx < 0
                b.push(0x72);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0x4000_0000);
                b.push(0x59); // idx >=_u 0x4000_0000
                b.push(0x72);
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 2);
                b.push(0x86); // i64.shl
                b.push(0x42);
                write_i64_leb(b, 4);
                b.push(0x7C); // i64.add
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x56); // (idx*4)+4 >_u len
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0xA7);
                b.push(0x41);
                write_i32_leb(b, 2);
                b.push(0x74); // i32.shl
                b.push(0x6A); // i32.add
                b.push(0x28); // i32.load
                write_u32_leb(b, 0);
                write_u32_leb(b, 16);
                b.push(0xAD); // i64.extend_i32_u
                b.push(0x0B);
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if matches!(op, PrimOp::StrByteAt | PrimOp::BytesGet) {
                // If s==0 || idx < 0 || idx >= [s+8] -> -1 else byte[s+16+idx]
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0xA7);
                b.push(0x22);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x45);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x53); // idx < 0
                b.push(0x72);
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, -1);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x5A); // idx >= len
                b.push(0x04);
                b.push(VALTYPE_I64);
                b.push(0x42);
                write_i64_leb(b, -1);
                b.push(0x05);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0xA7);
                b.push(0x6A);
                b.push(0x2D); // i32.load8_u
                write_u32_leb(b, 0);
                write_u32_leb(b, 16);
                b.push(0xAD);
                b.push(0x0B);
                b.push(0x0B);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if matches!(op, PrimOp::RefSet | PrimOp::ArrayNew | PrimOp::ArrayGet) {
                let f = match op {
                    PrimOp::RefSet => ctx
                        .extra_rt
                        .ref_set
                        .ok_or_else(|| LowerError::new("missing ref_set helper"))?,
                    PrimOp::ArrayNew => ctx
                        .extra_rt
                        .array_new
                        .ok_or_else(|| LowerError::new("missing array_new helper"))?,
                    PrimOp::ArrayGet => ctx
                        .extra_rt
                        .array_get
                        .ok_or_else(|| LowerError::new("missing array_get helper"))?,
                    _ => unreachable!(),
                };
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*lhs));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*rhs));
                b.push(0x10);
                write_u32_leb(b, f);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            if *op == PrimOp::ExactWord {
                push_word_addr(ctx, b, *lhs, *rhs);
                b.push(0x29); // i64.load
                write_u32_leb(b, 3);
                write_u32_leb(b, 16);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*lhs));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*rhs));
            match op {
                PrimOp::Add => b.push(0x7C),
                PrimOp::Sub => b.push(0x7D),
                PrimOp::Mul => b.push(0x7E),
                PrimOp::UMulHi | PrimOp::ExactToStr => {
                    let exact = exact_rt(ctx)?;
                    b.push(0x10);
                    write_u32_leb(
                        b,
                        if *op == PrimOp::UMulHi {
                            exact.umulh
                        } else {
                            exact.to_str
                        },
                    );
                }
                PrimOp::Div => b.push(0x7F),
                PrimOp::Mod => b.push(0x81),
                PrimOp::Eq => {
                    b.push(0x51);
                    b.push(0xAC);
                }
                PrimOp::Ne => {
                    b.push(0x52);
                    b.push(0xAC);
                }
                PrimOp::Lt => {
                    b.push(0x53);
                    b.push(0xAC);
                }
                PrimOp::Gt => {
                    b.push(0x55);
                    b.push(0xAC);
                }
                PrimOp::Le => {
                    b.push(0x57);
                    b.push(0xAC);
                }
                PrimOp::Ge => {
                    b.push(0x59);
                    b.push(0xAC);
                }
                PrimOp::Append => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.append);
                }
                PrimOp::StrEq => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.str_eq);
                }
                PrimOp::BitAnd => b.push(0x83),
                PrimOp::BitOr => b.push(0x84),
                PrimOp::BitXor => b.push(0x85),
                PrimOp::Shl => b.push(0x86),
                PrimOp::AShr => b.push(0x87),
                PrimOp::LShr => b.push(0x88),
                PrimOp::ULt => {
                    b.push(0x54);
                    b.push(0xAC);
                }
                PrimOp::ULe => {
                    b.push(0x58);
                    b.push(0xAC);
                }
                PrimOp::UGt => {
                    b.push(0x56);
                    b.push(0xAC);
                }
                PrimOp::UGe => {
                    b.push(0x5A);
                    b.push(0xAC);
                }
                PrimOp::FAdd | PrimOp::FSub | PrimOp::FMul | PrimOp::FDiv => {
                    // Convert both i64 bit operands on stack to f64 via drop+repush or scratch:
                    // Pop rhs/lhs? Wait: rhs is on top of stack; simplest is emit clean local reloads!
                    b.push(0x1A); // drop rhs
                    b.push(0x1A); // drop lhs
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*lhs));
                    b.push(0xBF);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*rhs));
                    b.push(0xBF);
                    b.push(match op {
                        PrimOp::FAdd => 0xA0,
                        PrimOp::FSub => 0xA1,
                        PrimOp::FMul => 0xA2,
                        PrimOp::FDiv => 0xA3,
                        _ => unreachable!(),
                    });
                    b.push(0xBD);
                }
                PrimOp::FEq
                | PrimOp::FNe
                | PrimOp::FLt
                | PrimOp::FLe
                | PrimOp::FGt
                | PrimOp::FGe => {
                    b.push(0x1A);
                    b.push(0x1A);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*lhs));
                    b.push(0xBF);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*rhs));
                    b.push(0xBF);
                    b.push(match op {
                        PrimOp::FEq => 0x61,
                        PrimOp::FNe => 0x62,
                        PrimOp::FLt => 0x63,
                        PrimOp::FGt => 0x64,
                        PrimOp::FLe => 0x65,
                        PrimOp::FGe => 0x66,
                        _ => unreachable!(),
                    });
                    b.push(0xAC);
                }
                _ => return Err(LowerError::new("unsupported binary op")),
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*then_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*else_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x1B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::AllocCon {
            dst,
            tag,
            fields,
            is_local,
        } => {
            if *is_local
                && let (Some(lbase), Some(&off)) =
                    (ctx.local_base, ctx.local_alloc_offsets.get(dst))
            {
                b.push(0x20);
                write_u32_leb(b, lbase);
                if off != 0 {
                    b.push(0x41);
                    write_i32_leb(b, off);
                    b.push(0x6A);
                }
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            } else {
                let byte_size = 16 + (fields.len() as i32) * 8;
                b.push(0x41);
                write_i32_leb(b, byte_size);
                b.push(0x10);
                write_u32_leb(b, ctx.rt.alloc);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            }
            emit_init_con_fields(ctx, b, *tag, fields);
            if *is_local && ctx.local_base.is_some() && ctx.local_alloc_offsets.contains_key(dst) {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x41);
                write_i32_leb(b, i32::MAX);
                b.push(0x36);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            if ctx.is_mt {
                push_atomic_load_i32(b, 0);
            } else {
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x46);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x10);
            write_u32_leb(b, ctx.rt.drop_reuse);
            b.push(0x0B);
            b.push(0x05);
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst_token));
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
            guaranteed_unique,
        } => {
            if *guaranteed_unique {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0xA7);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
            } else {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x52);
                b.push(0x04);
                b.push(BLOCKTYPE_EMPTY);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*token));
                b.push(0xA7);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x05);
                let byte_size = 16 + (fields.len() as i32) * 8;
                b.push(0x41);
                write_i32_leb(b, byte_size);
                b.push(0x10);
                write_u32_leb(b, ctx.rt.alloc);
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x0B);
            }
            emit_init_con_fields(ctx, b, *tag, fields);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Dup { src } => {
            let src_ty = ctx.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                let s = ctx.local_of(*src);
                if calls_rc_directly(ctx, src_ty) {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.dup);
                } else {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                    b.push(0x50); // i64.eqz
                    b.push(0x04); // if
                    b.push(0x40); // void
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.dup);
                    b.push(0x0B); // end
                }
            }
        }
        SsaInst::Drop { src } => {
            let src_ty = ctx.vreg_types.get(*src).copied();
            if src_ty.is_none_or(ValType::may_be_heap_ptr) {
                let s = ctx.local_of(*src);
                if calls_rc_directly(ctx, src_ty) {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.drop);
                } else {
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x42);
                    write_i64_leb(b, 1);
                    b.push(0x83); // i64.and
                    b.push(0x50); // i64.eqz
                    b.push(0x04); // if
                    b.push(0x40); // void
                    b.push(0x20);
                    write_u32_leb(b, s);
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.drop);
                    b.push(0x0B); // end
                }
            }
        }
        SsaInst::LoadTag { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0xAC);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::LoadField { dst, src, index } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x29);
            write_u32_leb(b, 3);
            write_u32_leb(b, (16 + index * 8) as u32);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::StoreField {
            obj,
            byte_offset,
            val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, *byte_offset as u32);
        }
        SsaInst::MakeCyclic { .. } => {
            return Err(LowerError::new("this output has no cycle collection"));
        }
        SsaInst::MakeImmortal { obj } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x41);
            write_i32_leb(b, i32::MAX);
            if ctx.is_mt {
                push_atomic_store_i32(b, 0);
            } else {
                b.push(0x36);
                write_u32_leb(b, 2);
                write_u32_leb(b, 0);
            }
        }
        SsaInst::Call { dst, func, args } => {
            let idx = ctx
                .fn_lookup
                .get(func)
                .map(|m| m.wasm_idx)
                .ok_or_else(|| LowerError::new(format!("unknown function '{func}'")))?;
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            b.push(0x10);
            write_u32_leb(b, idx);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::MakeClosure {
            dst,
            func,
            captures,
        } => {
            if captures.is_empty()
                && let Some(&addr) = ctx.closure_addrs.get(func)
            {
                b.push(0x42);
                write_i64_leb(b, i64::from(addr));
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
                return Ok(());
            }
            let meta = ctx
                .fn_lookup
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let fn_id = meta
                .adapter_idx
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let total_arity = meta.arity as i32;
            let byte_size = 32 + (captures.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            // rc=1, tag=TAG_CLOSURE, cap_count, total_arity, fn_id
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_CLOSURE);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, captures.len() as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, total_arity);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, fn_id as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            let step_fn_id = if func.starts_with("__tramp_k_") && meta.step_id >= 0 {
                meta.step_id | 0x4000_0000
            } else {
                meta.step_id
            };
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, step_fn_id);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            for (idx, c) in captures.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*c));
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, (32 + idx * 8) as u32);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::MakeBounceClosure {
            dst,
            func,
            captures,
        } => {
            let meta = ctx
                .fn_lookup
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{func}'")))?;
            let bounce_id = meta
                .bounce_adapter_idx
                .ok_or_else(|| LowerError::new(format!("unknown bounce target '{func}'")))?;
            let mut non_ptr_mask: i32 = 0;
            for (i, c) in captures.iter().enumerate() {
                if i < 32
                    && ctx
                        .vreg_types
                        .get(*c)
                        .copied()
                        .is_some_and(|t| !t.may_be_heap_ptr())
                {
                    non_ptr_mask |= 1 << i;
                }
            }
            let total_arity = non_ptr_mask;
            let byte_size = 24 + (captures.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            // rc=1, tag=TAG_TRAMP_MORE, cap_count, total_arity, fn_id=bounce_id, step_fn_id=-1
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_TRAMP_MORE as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, captures.len() as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, total_arity);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, bounce_id as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, -1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            for (idx, c) in captures.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*c));
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, (24 + idx * 8) as u32);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::AllocThunk {
            dst,
            func: thunk_fn,
            captures,
            result_traced,
        } => {
            // Single-cell layout: max(32, 24 + caps*8)
            // [0: rc=1, 4: TAG_THUNK, 8: UNFORCED(0), 12: (result_traced<<31)|cap_count, 16: table_idx(i64), 24+: caps/result]
            let meta = ctx
                .fn_lookup
                .get(thunk_fn)
                .ok_or_else(|| LowerError::new(format!("unknown thunk target '{thunk_fn}'")))?;
            let table_idx = meta.thunk_table_idx.ok_or_else(|| {
                LowerError::new(format!("missing thunk table entry for '{thunk_fn}'"))
            })?;
            let size = 32i32.max(24 + (captures.len() as i32) * 8);
            let meta_word = (u32::from(*result_traced) << 31) | (captures.len() as u32);
            b.push(0x41);
            write_i32_leb(b, size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_THUNK as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, THUNK_STATE_UNFORCED as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, meta_word as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x42);
            write_i64_leb(b, i64::from(table_idx));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            if captures.is_empty() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, 24);
            } else {
                for (idx, c) in captures.iter().enumerate() {
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_i32_local);
                    b.push(0x20);
                    write_u32_leb(b, ctx.local_of(*c));
                    b.push(0x37);
                    write_u32_leb(b, 3);
                    write_u32_leb(b, (24 + idx * 8) as u32);
                }
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Force { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            if ctx
                .vreg_types
                .get(*src)
                .copied()
                .is_none_or(ValType::may_be_heap_ptr)
                && let Some(force_fn) = ctx.extra_rt.force
            {
                b.push(0x10);
                write_u32_leb(b, force_fn);
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ThunkYield {
            dst,
            thunk_self,
            child,
            cont_func,
        } => {
            // `dst` becomes the thunk function's return value; the instructions after it (the
            // drop of `child`, the return) still run (root ADR 0160).
            let meta = ctx
                .fn_lookup
                .get(cont_func)
                .ok_or_else(|| LowerError::new(format!("unknown thunk cont '{cont_func}'")))?;
            if ctx.is_mt {
                // Multi-threaded fallback: dst = cont_fn(thunk_self, force(child)), or a tagged 0
                // when forcing raised an error.
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*child));
                if let Some(force_fn) = ctx.extra_rt.force {
                    b.push(0x10);
                    write_u32_leb(b, force_fn);
                }
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i64_base);
                let mut has_cond = false;
                if let Some(ea) = ctx.exc_active_gl {
                    b.push(0x23);
                    write_u32_leb(b, ea);
                    has_cond = true;
                }
                if ctx.metering_active && !ctx.trap_on_error {
                    b.push(0x23);
                    write_u32_leb(b, GL_ERROR);
                    if has_cond {
                        b.push(0x72); // i32.or
                    }
                    has_cond = true;
                }
                if has_cond {
                    b.push(0x04);
                    b.push(VALTYPE_I64);
                    b.push(0x42);
                    write_i64_leb(b, 1); // tagged 0
                    b.push(0x05);
                }
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*thunk_self));
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i64_base);
                b.push(0x10);
                write_u32_leb(b, meta.wasm_idx);
                if has_cond {
                    b.push(0x0B);
                }
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            } else {
                let cg = ctx
                    .cont_globals
                    .ok_or_else(|| LowerError::new("missing thunk continuation globals"))?;
                let table_idx = meta.thunk_table_idx.ok_or_else(|| {
                    LowerError::new(format!("missing table entry for thunk cont '{cont_func}'"))
                })?;
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*child));
                b.push(0x24);
                write_u32_leb(b, cg.yield_child);
                b.push(0x42);
                write_i64_leb(b, i64::from(table_idx) + 1);
                b.push(0x24);
                write_u32_leb(b, cg.yield_cont);
                b.push(0x42);
                write_i64_leb(b, 1); // tagged 0
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
        }
        SsaInst::ExcThrow { val } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            let ev = ctx
                .exc_val_gl
                .ok_or_else(|| LowerError::new("missing exc_val global"))?;
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x24);
            write_u32_leb(b, ev);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x24);
            write_u32_leb(b, ea);
        }
        SsaInst::ExcCheck { dst } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            b.push(0x23);
            write_u32_leb(b, ea);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ExcTake { dst } => {
            let ea = ctx
                .exc_active_gl
                .ok_or_else(|| LowerError::new("missing exc_active global"))?;
            let ev = ctx
                .exc_val_gl
                .ok_or_else(|| LowerError::new("missing exc_val global"))?;
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x24);
            write_u32_leb(b, ea);
            b.push(0x23);
            write_u32_leb(b, ev);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x24);
            write_u32_leb(b, ev);
        }
        SsaInst::ClosureFlags { dst, closure } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x45);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x42);
            write_i64_leb(b, -1);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            b.push(0xAC); // i64.extend_i32_s
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, false);
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, true);
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::ApplyBounce { dst, bounce } => {
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*bounce));
            b.push(0xA7); // i32.wrap_i64
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28); // i32.load offset=16 (bounce_id)
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            b.push(0x11); // call_indirect
            write_u32_leb(b, ctx.ty_bounce_adapter);
            write_u32_leb(b, 0);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.reverse", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_reverse);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.range", [a0, a1]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a0));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a1));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_range);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.isEmpty", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x50); // i64.eqz
                b.push(0xAC); // i64.extend_i32_s
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("String.length", [s]) => {
                // [ptr + 8] as i64
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*s));
                b.push(0xA7);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => {
                return Err(LowerError::new(format!(
                    "backend has no lowering for builtin '{name}' with {} argument(s)",
                    args.len()
                )));
            }
        },
        SsaInst::HostCall {
            dst,
            eff,
            op,
            import_module,
            import_name,
            args,
            arg_types,
            ret_type,
            metered,
            ..
        } => {
            let m = import_module
                .as_deref()
                .unwrap_or(ctx.default_host_module)
                .to_owned();
            let n = import_name.clone().unwrap_or_else(|| op.replace('.', "_"));
            let import_idx = ctx.host_import_indices[&(m, n)];
            if let Some(enter_fn) = ctx.extra_rt.enter_call {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, enter_fn);
            }
            for (idx, a) in args.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
                if arg_types.get(idx).copied() == Some(ValType::HostOpaque) {
                    // Unbox [ptr + 16] raw handle (i64) when crossing host ABI
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0x29); // i64.load
                    write_u32_leb(b, 3);
                    write_u32_leb(b, 16);
                }
            }
            if *metered && ctx.metering_active {
                b.push(0x41);
                write_i32_leb(b, SCRATCH_HOST_COST_ADDR);
            }
            b.push(0x10);
            write_u32_leb(b, import_idx);
            if *ret_type == ValType::HostOpaque {
                let box_fn = ctx
                    .extra_rt
                    .box_opaque
                    .ok_or_else(|| LowerError::new("missing box_opaque helper"))?;
                let type_id = eff
                    .as_ref()
                    .and_then(|e| ctx.opaque_type_ids.get(e).copied())
                    .unwrap_or(0) as i32;
                b.push(0x21);
                write_u32_leb(b, ctx.tmp_i64_base);
                b.push(0x41);
                write_i32_leb(b, type_id);
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i64_base);
                b.push(0x10);
                write_u32_leb(b, box_fn);
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
            if let Some(exit_fn) = ctx.extra_rt.exit_call {
                b.push(0x10);
                write_u32_leb(b, exit_fn);
            }
            if *metered
                && ctx.metering_active
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x41);
                write_i32_leb(b, SCRATCH_HOST_COST_ADDR);
                b.push(0x29); // i64.load
                write_u32_leb(b, 3);
                write_u32_leb(b, 0);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
        }
        SsaInst::Copy { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstTaggedInt { dst, raw_bits } => {
            b.push(0x42);
            write_i64_leb(b, *raw_bits);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::TagImm63 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x84); // i64.or
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UntagImm63 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BoxInt { dst, src } => {
            let s = ctx.local_of(*src);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x51); // i64.eq
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x86); // i64.shl
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x84); // i64.or
            b.push(0x05);
            b.push(0x41);
            write_i32_leb(b, 24);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_I64 as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD); // i64.extend_i32_u
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::BoxF64 { dst, src } => {
            b.push(0x41);
            write_i32_leb(b, 24);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_F64 as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 0);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD); // i64.extend_i32_u
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnboxInt { dst, src } => {
            let s = ctx.local_of(*src);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x83); // i64.and
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0xA7); // i32.wrap_i64
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnboxF64 { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7); // i32.wrap_i64
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::DecodeBits { dst, src } => {
            let s = ctx.local_of(*src);
            // if (src & 1) != 0 -> src >> 1
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x83); // i64.and
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52); // i64.ne
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 1);
            b.push(0x87); // i64.shr_s
            b.push(0x05);
            // else if src < 0x1_0000_0000 && (ptr = i32.wrap(src)) >= heap_init + 8 && (ptr & 7) == 0
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x42);
            write_i64_leb(b, 0x1_0000_0000);
            b.push(0x53); // i64.lt_u
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0xA7); // i32.wrap_i64
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, ctx.heap_init + 8);
            b.push(0x4F); // i32.ge_u
            b.push(0x71); // i32.and
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, 7);
            b.push(0x71);
            b.push(0x45); // (ptr & 7) == 0
            b.push(0x71); // i32.and
            b.push(0x04);
            b.push(VALTYPE_I64);
            // tag = [ptr + 4]
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28); // i32.load
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_I64 as i32);
            b.push(0x46); // i32.eq
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x41);
            write_i32_leb(b, TAG_BOXED_F64 as i32);
            b.push(0x46); // i32.eq
            b.push(0x72); // i32.or
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x29); // i64.load
            write_u32_leb(b, 3);
            write_u32_leb(b, 16);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x0B);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, s);
            b.push(0x0B);
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdSplat {
            dst, elem, scalar, ..
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*scalar));
            match elem {
                SimdElem::I8 => {
                    b.push(0xA7); // i32.wrap_i64
                    b.push(0xFD);
                    write_u32_leb(b, 15); // i8x16.splat
                }
                SimdElem::I32 => {
                    b.push(0xA7);
                    b.push(0xFD);
                    write_u32_leb(b, 17); // i32x4.splat
                }
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 18); // i64x2.splat
                }
                SimdElem::F64 => {
                    b.push(0xBF); // f64.reinterpret_i64
                    b.push(0xFD);
                    write_u32_leb(b, 20); // f64x2.splat
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdIota { dst, elem, .. } => {
            match elem {
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 12); // v128.const
                    b.extend_from_slice(&0i64.to_le_bytes());
                    b.extend_from_slice(&1i64.to_le_bytes());
                }
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported wasm SimdIota {elem:?}"
                    )));
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdLoad {
            dst,
            elem,
            base_ptr,
            index,
            header_bytes,
            ..
        } => {
            emit_simd_elem_addr(ctx, b, *base_ptr, *index, *elem);
            b.push(0xFD);
            write_u32_leb(b, 0); // v128.load
            write_u32_leb(b, 0); // align=1
            write_u32_leb(b, *header_bytes);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdStore {
            elem,
            base_ptr,
            index,
            header_bytes,
            val,
            ..
        } => {
            emit_simd_elem_addr(ctx, b, *base_ptr, *index, *elem);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0xFD);
            write_u32_leb(b, 11); // v128.store
            write_u32_leb(b, 0); // align=1
            write_u32_leb(b, *header_bytes);
        }
        SsaInst::SimdBinOp {
            dst,
            elem,
            op,
            lhs,
            rhs,
            ..
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*lhs));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*rhs));
            let simd_op = |b: &mut Vec<u8>, opcode: u32| {
                b.push(0xFD);
                write_u32_leb(b, opcode);
            };
            let opcode: u32 = match (elem, op) {
                (SimdElem::I64, SimdBinOpKind::AddBytes) => {
                    simd_op(b, 125); // i16x8.extadd_pairwise_i8x16_u
                    simd_op(b, 127); // i32x4.extadd_pairwise_i16x8_u
                    b.push(0x22);
                    write_u32_leb(b, ctx.tmp_v128_base);
                    simd_op(b, 201); // i64x2.extend_low_i32x4_u
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_v128_base);
                    simd_op(b, 202); // i64x2.extend_high_i32x4_u
                    simd_op(b, 206); // i64x2.add
                    206
                }
                (SimdElem::I64, SimdBinOpKind::Untag63) => {
                    b.push(0x1A); // drop the repeated operand
                    b.push(0x41);
                    write_i32_leb(b, 1);
                    204 // i64x2.shr_s
                }
                (SimdElem::I64, SimdBinOpKind::ImmOk) => {
                    // (lhs << 63) & !rhs
                    b.push(0x21);
                    write_u32_leb(b, ctx.tmp_v128_base);
                    b.push(0x41);
                    write_i32_leb(b, 63);
                    simd_op(b, 203); // i64x2.shl
                    b.push(0x20);
                    write_u32_leb(b, ctx.tmp_v128_base);
                    79 // v128.andnot
                }
                (_, SimdBinOpKind::BitAnd) => 78, // v128.and
                (_, SimdBinOpKind::BitOr) => 80,  // v128.or
                (_, SimdBinOpKind::BitXor) => 81, // v128.xor
                (SimdElem::I8, SimdBinOpKind::Add) => 110,
                (SimdElem::I8, SimdBinOpKind::Sub) => 113,
                (SimdElem::I32, SimdBinOpKind::Add) => 174,
                (SimdElem::I32, SimdBinOpKind::Sub) => 177,
                (SimdElem::I32, SimdBinOpKind::Mul) => 181,
                (SimdElem::I64, SimdBinOpKind::Add) => 206,
                (SimdElem::I64, SimdBinOpKind::Sub) => 209,
                (SimdElem::I64, SimdBinOpKind::Mul) => 213,
                (SimdElem::F64, SimdBinOpKind::FAdd) => 240,
                (SimdElem::F64, SimdBinOpKind::FSub) => 241,
                (SimdElem::F64, SimdBinOpKind::FMul) => 242,
                _ => {
                    return Err(LowerError::new(format!(
                        "unsupported wasm SimdBinOp {elem:?} {op:?}"
                    )));
                }
            };
            b.push(0xFD);
            write_u32_leb(b, opcode);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdReduce {
            dst, elem, op, vec, ..
        } => {
            let vloc = ctx.local_of(*vec);
            match elem {
                SimdElem::I64 => {
                    b.push(0x20);
                    write_u32_leb(b, vloc);
                    b.push(0xFD);
                    write_u32_leb(b, 29); // i64x2.extract_lane
                    b.push(0);
                    b.push(0x20);
                    write_u32_leb(b, vloc);
                    b.push(0xFD);
                    write_u32_leb(b, 29);
                    b.push(1);
                    b.push(match op {
                        SimdReduceKind::Add => 0x7C,    // i64.add
                        SimdReduceKind::BitAnd => 0x83, // i64.and
                        SimdReduceKind::BitOr => 0x84,  // i64.or
                        SimdReduceKind::BitXor => 0x85, // i64.xor
                        SimdReduceKind::AllOdd | SimdReduceKind::AllNegative => 0x83,
                    });
                    match op {
                        SimdReduceKind::AllOdd => {
                            b.push(0x42);
                            write_i64_leb(b, 1);
                            b.push(0x83); // i64.and
                        }
                        SimdReduceKind::AllNegative => {
                            b.push(0x42);
                            write_i64_leb(b, 63);
                            b.push(0x88); // i64.shr_u
                        }
                        _ => {}
                    }
                }
                SimdElem::I32 => {
                    for lane in 0u8..4 {
                        b.push(0x20);
                        write_u32_leb(b, vloc);
                        b.push(0xFD);
                        write_u32_leb(b, 27); // i32x4.extract_lane
                        b.push(lane);
                        if lane > 0 {
                            b.push(match op {
                                SimdReduceKind::Add => 0x6A,
                                SimdReduceKind::BitAnd => 0x71,
                                SimdReduceKind::BitOr => 0x72,
                                SimdReduceKind::BitXor => 0x73,
                                SimdReduceKind::AllOdd | SimdReduceKind::AllNegative => {
                                    return Err(LowerError::new("lane checks need 64-bit lanes"));
                                }
                            });
                        }
                    }
                    b.push(0xAC); // i64.extend_i32_s
                }
                SimdElem::I8 => {
                    for lane in 0u8..16 {
                        b.push(0x20);
                        write_u32_leb(b, vloc);
                        b.push(0xFD);
                        write_u32_leb(b, 22); // i8x16.extract_lane_u
                        b.push(lane);
                        if lane > 0 {
                            b.push(match op {
                                SimdReduceKind::Add => 0x6A,
                                SimdReduceKind::BitAnd => 0x71,
                                SimdReduceKind::BitOr => 0x72,
                                SimdReduceKind::BitXor => 0x73,
                                SimdReduceKind::AllOdd | SimdReduceKind::AllNegative => {
                                    return Err(LowerError::new("lane checks need 64-bit lanes"));
                                }
                            });
                        }
                    }
                    if *op == SimdReduceKind::Add {
                        b.push(0x41);
                        write_i32_leb(b, 0xFF);
                        b.push(0x71);
                    }
                    b.push(0xAD); // i64.extend_i32_u
                }
                SimdElem::F64 => {
                    return Err(LowerError::new("unsupported wasm SimdReduce for F64"));
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::SimdExtractLane {
            dst,
            elem,
            vec,
            lane,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*vec));
            match elem {
                SimdElem::I8 => {
                    b.push(0xFD);
                    write_u32_leb(b, 22);
                    b.push(*lane);
                    b.push(0xAD);
                }
                SimdElem::I32 => {
                    b.push(0xFD);
                    write_u32_leb(b, 27);
                    b.push(*lane);
                    b.push(0xAC);
                }
                SimdElem::I64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 29);
                    b.push(*lane);
                }
                SimdElem::F64 => {
                    b.push(0xFD);
                    write_u32_leb(b, 33);
                    b.push(*lane);
                    b.push(0xBD); // i64.reinterpret_f64
                }
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
    }
    Ok(())
}

fn emit_simd_elem_addr(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    base_ptr: VReg,
    index: VReg,
    elem: SimdElem,
) {
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(base_ptr));
    b.push(0xA7); // i32.wrap_i64
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(index));
    b.push(0xA7);
    match elem {
        SimdElem::I64 | SimdElem::F64 => {
            b.push(0x41);
            write_i32_leb(b, 3);
            b.push(0x74); // i32.shl
        }
        SimdElem::I32 => {
            b.push(0x41);
            write_i32_leb(b, 2);
            b.push(0x74);
        }
        SimdElem::I8 => {}
    }
    b.push(0x6A); // i32.add
}

fn emit_init_con_fields(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, tag: u32, fields: &[VReg]) {
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, tag as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, fields.len() as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    let mut ptr_mask: u32 = 0;
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32
                && ctx
                    .vreg_types
                    .get(*f)
                    .copied()
                    .is_some_and(ValType::trace_in_ptr_mask)
            {
                ptr_mask |= 1u32 << idx;
            }
        }
    }
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, ptr_mask as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    for (idx, f) in fields.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.tmp_i32_local);
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*f));
        b.push(0x37);
        write_u32_leb(b, 3);
        write_u32_leb(b, (16 + idx * 8) as u32);
    }
}

fn emit_term(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    cur_bb: usize,
    term: &SsaTerm,
    loop_depth: Option<u32>,
) -> Result<(), LowerError> {
    match term {
        SsaTerm::Return { val } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            b.push(0x0F);
        }
        SsaTerm::TailCall { func: callee, args } => {
            let idx = ctx
                .fn_lookup
                .get(callee)
                .map(|m| m.wasm_idx)
                .ok_or_else(|| LowerError::new(format!("unknown tail callee '{callee}'")))?;
            if let Some(consume_fn) = ctx.extra_rt.consume_fuel {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            match ctx.tail_mode {
                TailCallMode::ReturnCall => {
                    b.push(0x12);
                    write_u32_leb(b, idx);
                }
                TailCallMode::PlainCall => {
                    b.push(0x10);
                    write_u32_leb(b, idx);
                    b.push(0x0F);
                }
            }
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            if let Some(consume_fn) = ctx.extra_rt.consume_fuel {
                b.push(0x42);
                write_i64_leb(b, 1);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.apply1);
            }
            if let (Some(gl_sp), Some(sp_save)) = (ctx.gl_local_sp, ctx.local_sp_save) {
                b.push(0x20);
                write_u32_leb(b, sp_save);
                b.push(0x24);
                write_u32_leb(b, gl_sp);
            }
            b.push(0x0F);
        }
        SsaTerm::Br { target, args } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("Br in single-block fn"))?;
            if *target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                let cost = ctx.edge_fuel[cur_bb].cast_signed();
                b.push(0x42);
                write_i64_leb(b, cost);
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *target, args);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("CondBr in single-block fn"))?;
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            if *then_target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x42);
                write_i64_leb(b, ctx.edge_fuel[cur_bb].cast_signed());
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *then_target, then_args);
            b.push(0x05);
            if *else_target <= cur_bb
                && let Some(consume_fn) = ctx.extra_rt.consume_fuel
            {
                b.push(0x42);
                write_i64_leb(b, ctx.edge_fuel[cur_bb].cast_signed());
                b.push(0x10);
                write_u32_leb(b, consume_fn);
            }
            emit_branch_assign(ctx, b, func, *else_target, else_args);
            b.push(0x0B);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::Trap => {
            b.push(0x00);
        }
        SsaTerm::RuntimeFail { code } => {
            let fail_fn = ctx
                .extra_rt
                .runtime_fail
                .ok_or_else(|| LowerError::new("missing runtime_fail helper"))?;
            b.push(0x41);
            write_i32_leb(b, wasm_runtime_fail_code(*code));
            b.push(0x10);
            write_u32_leb(b, fail_fn);
            b.push(0x00);
        }
    }
    Ok(())
}

fn emit_branch_assign(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
) {
    emit_edge_args(ctx, b, func, target, args);
    b.push(0x41);
    write_i32_leb(b, target as i32);
    b.push(0x21);
    write_u32_leb(b, ctx.pc_local);
}

fn emit_edge_args(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
) {
    let target_params = &func.blocks[target].params;
    for (i, a) in args.iter().enumerate() {
        let is_simd = matches!(
            func.vreg_types.get(target_params[i]),
            Some(ValType::Simd128 | ValType::Simd256)
        );
        let tmp = if is_simd {
            ctx.tmp_v128_base + i as u32
        } else {
            ctx.tmp_i64_base + i as u32
        };
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x21);
        write_u32_leb(b, tmp);
    }
    for (i, param) in target_params.iter().enumerate() {
        let is_simd = matches!(
            func.vreg_types.get(*param),
            Some(ValType::Simd128 | ValType::Simd256)
        );
        let tmp = if is_simd {
            ctx.tmp_v128_base + i as u32
        } else {
            ctx.tmp_i64_base + i as u32
        };
        b.push(0x20);
        write_u32_leb(b, tmp);
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(*param));
    }
}

#[cfg(test)]
#[path = "../../../../tests/support/capped.rs"]
mod capped;

#[cfg(test)]
mod tests {
    use super::super::{TailCallMode, emit_wasm_wasip1};
    use super::shares_locals;
    use mimoid_ir::builtins::ValType;
    use mimoid_ir::mcore::{PrimOp, Purity};
    use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};

    #[test]
    fn adr0163_i2_backend_default_arm_errors() {
        let p = SsaProgram {
            origins: Vec::new(),
            thunk_origins: Default::default(),
            cafs: Vec::new(),
            funcs: vec![SsaFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::Builtin {
                        dst: 0,
                        name: "nope".to_owned(),
                        args: vec![],
                    }],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
                vreg_types: vec![ValType::Unknown],
                ret_type: ValType::Unknown,
                purity: Purity::TotalPure,
            }],
            ctors: Default::default(),
            host_effects: vec![],
            reachable_ctors: None,
        };
        let err = emit_wasm_wasip1(&p, TailCallMode::PlainCall).expect_err("unknown builtin");
        assert!(
            err.message
                .contains("backend has no lowering for builtin 'nope' with 0 argument(s)"),
            "{err:?}"
        );
    }

    thread_local! {
        /// Lets a test build functions that `check_definitions` stops.
        pub(super) static ALLOW_UNDEFINED_READS: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }

    fn add(dst: usize, lhs: usize, rhs: usize) -> SsaInst {
        SsaInst::BinOp {
            dst,
            op: PrimOp::Add,
            lhs,
            rhs,
        }
    }
    fn block(id: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
        SsaBlock {
            id,
            params: vec![],
            insts,
            term,
        }
    }
    fn func(name: &str, num_vregs: usize, vreg_type: ValType, blocks: Vec<SsaBlock>) -> SsaFunc {
        SsaFunc {
            name: name.to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: Default::default(),
            unique_params: Default::default(),
            returns_bounce: false,
            step_func: None,
            blocks,
            num_vregs,
            vreg_types: vec![vreg_type; num_vregs],
            ret_type: vreg_type,
            purity: Purity::TotalPure,
        }
    }
    fn wasm(funcs: Vec<SsaFunc>) -> Vec<u8> {
        let p = SsaProgram {
            origins: Vec::new(),
            thunk_origins: Default::default(),
            cafs: Vec::new(),
            funcs,
            ctors: Default::default(),
            host_effects: vec![],
            reachable_ctors: None,
        };
        emit_wasm_wasip1(&p, TailCallMode::PlainCall).expect("emit wasm")
    }

    fn chain(num_vregs: usize) -> SsaFunc {
        func(
            "chain",
            num_vregs,
            ValType::Scalar,
            vec![block(
                0,
                (1..100).map(|v| add(v, v - 1, v - 1)).collect(),
                SsaTerm::Return { val: 99 },
            )],
        )
    }

    #[test]
    fn adr0228_i4_limit_boundary() {
        // One block without `Dup` and `Drop`, so the product is the number of registers.
        assert!(!shares_locals(&chain(1 << 20)));
        assert!(shares_locals(&chain((1 << 20) + 1)));

        let rc = |ty| {
            let mut f = func(
                "rc",
                1 << 19,
                ty,
                vec![block(
                    0,
                    vec![SsaInst::Dup { src: 0 }, SsaInst::Drop { src: 0 }],
                    SsaTerm::Return { val: 0 },
                )],
            );
            let above = shares_locals(&f);
            f.blocks[0].insts.pop();
            (above, shares_locals(&f))
        };
        for ty in [ValType::Unknown, ValType::SmallInt] {
            assert_eq!(rc(ty), (true, false), "{ty:?}");
        }
        for ty in [
            ValType::HeapPtr,
            ValType::Bytes,
            ValType::HostOpaque,
            ValType::Scalar,
            ValType::Float64,
        ] {
            assert_eq!(rc(ty), (false, false), "{ty:?}");
        }
    }

    #[test]
    fn adr0228_i5_same_output_twice() {
        let emit = || wasm(vec![chain((1 << 20) + 1)]);
        assert_eq!(emit(), emit());
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "one: registers [3] are read before they are defined")]
    fn adr0228_i6_undefined_reads_stop_a_debug_build() {
        wasm(vec![undefined_in_one_block(6)]);
    }

    /// Nothing defines 3. 1 and 2 end before 4 starts.
    fn undefined_in_one_block(num_vregs: usize) -> SsaFunc {
        let insts = vec![add(1, 0, 0), add(2, 1, 1), add(4, 3, 0)];
        let blocks = vec![block(0, insts, SsaTerm::Return { val: 4 })];
        func("one", num_vregs, ValType::Scalar, blocks)
    }
    /// Only one side of the branch defines 3.
    fn undefined_on_one_side(num_vregs: usize) -> SsaFunc {
        let branch = SsaTerm::CondBr {
            cond: 0,
            then_target: 1,
            then_args: vec![],
            else_target: 2,
            else_args: vec![],
        };
        let next = SsaTerm::Br {
            target: 2,
            args: vec![],
        };
        let blocks = vec![
            block(0, vec![add(1, 0, 0), add(2, 1, 1)], branch),
            block(1, vec![add(3, 0, 0)], next),
            block(2, vec![add(4, 3, 0)], SsaTerm::Return { val: 4 }),
        ];
        func("two", num_vregs, ValType::Scalar, blocks)
    }

    #[test]
    fn adr0228_i6_undefined_reads_stay_zero() {
        ALLOW_UNDEFINED_READS.set(true);
        let outputs: Vec<String> = [6, (1 << 20) + 1]
            .into_iter()
            .map(|num_vregs| {
                let funcs = vec![
                    undefined_in_one_block(num_vregs),
                    undefined_on_one_side(num_vregs),
                ];
                assert!(funcs.iter().all(|f| shares_locals(f) == (num_vregs > 6)));
                run_in_node(&wasm(funcs), num_vregs)
            })
            .collect();
        ALLOW_UNDEFINED_READS.set(false);
        // `two(0)` comes from the side that does not define 3.
        assert_eq!(outputs, ["7 21 0", "7 21 0"]);
    }

    fn run_in_node(wasm: &[u8], tag: usize) -> String {
        let dir = std::env::temp_dir().join(format!("mimoid_adr0228_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("m.wasm");
        std::fs::write(&path, wasm).expect("write wasm");
        let script = "const m = new WebAssembly.Module(require('fs').readFileSync(process.argv[1]));\
            const imports = {};\
            for (const { module, name } of WebAssembly.Module.imports(m))\
              (imports[module] ??= {})[name] = () => 0;\
            const { one, two } = new WebAssembly.Instance(m, imports).exports;\
            console.log(`${one(7n)} ${two(7n)} ${two(0n)}`);";
        let mut node = std::process::Command::new("node");
        let (out, _) = super::capped::output_below(node.args(["-e", script]).arg(&path), 1000);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("UTF-8")
            .trim()
            .to_owned()
    }
}
