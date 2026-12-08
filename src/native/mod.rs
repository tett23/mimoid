pub mod aarch64;
pub mod elf;
pub mod macho;
pub mod x86_64;

use crate::EmitKind;
use crate::TargetTriple;
use crate::builtins::ValType;
use crate::mcore::{LowerError, PrimOp};
use crate::mssa::{BlockId, SsaFunc, SsaInst, SsaProgram, SsaTerm, VReg};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegLoc {
    Reg(u8),
    Stack(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct RegAllocConfig<'a> {
    pub caller_saved: &'a [u8],
    pub callee_saved: &'a [u8],
    pub direct_tail_arg_limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegAllocPlan {
    pub locs: Vec<RegLoc>,
    pub used_callee: Vec<u8>,
    pub spill_count: usize,
}

fn inst_defs_uses(
    inst: &SsaInst,
    vreg_types: &[ValType],
) -> (Option<VReg>, Vec<VReg>, Vec<VReg>, bool) {
    match inst {
        SsaInst::ConstInt { dst, .. }
        | SsaInst::ConstBool { dst, .. }
        | SsaInst::ConstStr { dst, .. } => (Some(*dst), Vec::new(), Vec::new(), false),
        SsaInst::UnOp { dst, arg, .. }
        | SsaInst::LoadTag { dst, src: arg }
        | SsaInst::LoadField { dst, src: arg, .. }
        | SsaInst::ClosureFlags { dst, closure: arg }
        | SsaInst::Copy { dst, src: arg } => (Some(*dst), vec![*arg], Vec::new(), false),
        SsaInst::StoreField { obj, val, .. } => (None, vec![*obj, *val], Vec::new(), false),
        SsaInst::MakeImmortal { obj } => (None, vec![*obj], Vec::new(), false),
        SsaInst::DropReuse { dst_token, src, .. } => {
            (Some(*dst_token), vec![*src], Vec::new(), true)
        }
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            let is_call = matches!(op, PrimOp::Append | PrimOp::StrEq);
            (Some(*dst), vec![*lhs, *rhs], Vec::new(), is_call)
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => (
            Some(*dst),
            vec![*cond, *then_val, *else_val],
            Vec::new(),
            false,
        ),
        SsaInst::AllocCon { dst, fields, .. } => (Some(*dst), Vec::new(), fields.clone(), true),
        SsaInst::AllocReuse {
            dst, token, fields, ..
        } => (Some(*dst), vec![*token], fields.clone(), true),
        SsaInst::Dup { src } | SsaInst::Drop { src } => {
            if vreg_types.get(*src).copied() == Some(ValType::Scalar) {
                (None, Vec::new(), Vec::new(), false)
            } else {
                (None, vec![*src], Vec::new(), true)
            }
        }
        SsaInst::Call { dst, args, .. } => (Some(*dst), args.clone(), Vec::new(), true),
        SsaInst::MakeClosure { dst, captures, .. } => {
            (Some(*dst), Vec::new(), captures.clone(), true)
        }
        SsaInst::ApplyClosure { dst, closure, args }
        | SsaInst::ApplyClosureStep { dst, closure, args } => {
            (Some(*dst), vec![*closure], args.clone(), true)
        }
        SsaInst::Builtin { dst, name, args } => {
            let is_call = matches!(
                name.as_str(),
                "List.length" | "List.reverse" | "List.range" | "List.isEmpty"
            );
            (Some(*dst), args.clone(), Vec::new(), is_call)
        }
    }
}

fn term_uses_succs(
    term: &SsaTerm,
    direct_tail_arg_limit: usize,
) -> (Vec<VReg>, Vec<VReg>, Vec<BlockId>, bool) {
    match term {
        SsaTerm::Return { val } => (vec![*val], Vec::new(), Vec::new(), false),
        SsaTerm::TailCall { args, .. } => (
            args.clone(),
            Vec::new(),
            Vec::new(),
            args.len() > direct_tail_arg_limit,
        ),
        SsaTerm::TailApplyClosure { closure, args } => {
            (vec![*closure], args.clone(), Vec::new(), true)
        }
        SsaTerm::Br { target, args } => (args.clone(), Vec::new(), vec![*target], false),
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let mut uses = vec![*cond];
            uses.extend_from_slice(then_args);
            uses.extend_from_slice(else_args);
            (uses, Vec::new(), vec![*then_target, *else_target], false)
        }
        SsaTerm::Trap => (Vec::new(), Vec::new(), Vec::new(), false),
    }
}

/// Allocates physical registers or spill indices for an `SsaFunc` via backward CFG liveness
/// and call-crossing-aware linear scan.
#[must_use]
pub fn allocate_linear_scan(func: &SsaFunc, cfg: &RegAllocConfig<'_>) -> RegAllocPlan {
    let n = func.num_vregs;
    if n == 0 {
        return RegAllocPlan {
            locs: Vec::new(),
            used_callee: Vec::new(),
            spill_count: 0,
        };
    }

    let nb = func.blocks.len();
    let mut blk_uses: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); nb];
    let mut blk_defs: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); nb];
    let mut blk_succs: Vec<Vec<BlockId>> = vec![Vec::new(); nb];

    for (bi, bb) in func.blocks.iter().enumerate() {
        for &p in &bb.params {
            blk_defs[bi].insert(p);
        }
        for inst in &bb.insts {
            let (def, pre_uses, post_uses, _) = inst_defs_uses(inst, &func.vreg_types);
            for u in pre_uses.into_iter().chain(post_uses) {
                if !blk_defs[bi].contains(&u) {
                    blk_uses[bi].insert(u);
                }
            }
            if let Some(d) = def {
                blk_defs[bi].insert(d);
            }
        }
        let (tuses, tpost, succs, _) = term_uses_succs(&bb.term, cfg.direct_tail_arg_limit);
        for u in tuses.into_iter().chain(tpost) {
            if !blk_defs[bi].contains(&u) {
                blk_uses[bi].insert(u);
            }
        }
        blk_succs[bi] = succs;
    }

    let mut live_in: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); nb];
    let mut live_out: Vec<BTreeSet<VReg>> = vec![BTreeSet::new(); nb];
    let mut changed = true;
    while changed {
        changed = false;
        for bi in (0..nb).rev() {
            let mut out = BTreeSet::new();
            for &s in &blk_succs[bi] {
                for &v in &live_in[s] {
                    out.insert(v);
                }
            }
            let mut lin = blk_uses[bi].clone();
            for &v in &out {
                if !blk_defs[bi].contains(&v) {
                    lin.insert(v);
                }
            }
            if out != live_out[bi] || lin != live_in[bi] {
                live_out[bi] = out;
                live_in[bi] = lin;
                changed = true;
            }
        }
    }

    let mut pos = 0usize;
    let mut blk_start = vec![0usize; nb];
    let mut blk_end = vec![0usize; nb];
    let mut start = vec![usize::MAX; n];
    let mut end = vec![0usize; n];
    let mut call_positions = Vec::new();

    for &p in &func.params {
        if p < n {
            start[p] = 0;
            end[p] = end[p].max(1);
        }
    }
    pos += 2;

    for (bi, bb) in func.blocks.iter().enumerate() {
        blk_start[bi] = pos;
        for &p in &bb.params {
            if p < n {
                start[p] = start[p].min(pos);
                end[p] = end[p].max(pos + 1);
            }
        }
        pos += 1;
        for inst in &bb.insts {
            pos += 1;
            let (def, pre_uses, post_uses, is_call) = inst_defs_uses(inst, &func.vreg_types);
            for u in pre_uses {
                if u < n {
                    start[u] = start[u].min(pos);
                    end[u] = end[u].max(pos);
                }
            }
            pos += 1;
            if is_call {
                call_positions.push(pos);
            }
            pos += 1;
            for u in post_uses {
                if u < n {
                    start[u] = start[u].min(pos);
                    end[u] = end[u].max(pos);
                }
            }
            if let Some(d) = def
                && d < n
            {
                start[d] = start[d].min(pos);
                end[d] = end[d].max(pos);
            }
        }
        pos += 1;
        let (tuses, tpost, _, is_call) = term_uses_succs(&bb.term, cfg.direct_tail_arg_limit);
        for u in tuses {
            if u < n {
                start[u] = start[u].min(pos);
                end[u] = end[u].max(pos);
            }
        }
        pos += 1;
        if is_call {
            call_positions.push(pos);
        }
        pos += 1;
        for u in tpost {
            if u < n {
                start[u] = start[u].min(pos);
                end[u] = end[u].max(pos);
            }
        }
        blk_end[bi] = pos;
    }

    for bi in 0..nb {
        for &v in &live_in[bi] {
            if v < n {
                start[v] = start[v].min(blk_start[bi]);
                end[v] = end[v].max(blk_start[bi]);
            }
        }
        for &v in &live_out[bi] {
            if v < n {
                start[v] = start[v].min(blk_end[bi]);
                end[v] = end[v].max(blk_end[bi]);
            }
        }
    }

    let mut intervals: Vec<(usize, usize, VReg, bool)> = Vec::with_capacity(n);
    for v in 0..n {
        if start[v] == usize::MAX {
            start[v] = 0;
            end[v] = 0;
        }
        let crosses_call = call_positions
            .iter()
            .any(|&cp| start[v] < cp && cp < end[v]);
        intervals.push((start[v], end[v], v, crosses_call));
    }
    intervals.sort_by_key(|&(s, e, v, _)| (s, e, v));

    let mut active_caller: Vec<(usize, VReg, u8)> = Vec::new();
    let mut active_callee: Vec<(usize, VReg, u8)> = Vec::new();
    let mut free_caller: Vec<u8> = cfg.caller_saved.iter().copied().rev().collect();
    let mut free_callee: Vec<u8> = cfg.callee_saved.iter().copied().rev().collect();
    let mut used_callee_set = BTreeSet::new();
    let mut reg_of: Vec<Option<u8>> = vec![None; n];
    let mut spill_idx: Vec<Option<usize>> = vec![None; n];
    let mut next_spill = 0usize;

    for (s, e, v, crosses_call) in intervals {
        active_caller.retain(|&(ae, _, r)| {
            if ae <= s {
                free_caller.push(r);
                false
            } else {
                true
            }
        });
        active_callee.retain(|&(ae, _, r)| {
            if ae <= s {
                free_callee.push(r);
                false
            } else {
                true
            }
        });

        let spill_from = |active: &mut Vec<(usize, VReg, u8)>,
                          reg_of: &mut [Option<u8>],
                          spill_idx: &mut [Option<usize>],
                          next_spill: &mut usize|
         -> Option<u8> {
            let pos_max = active
                .iter()
                .enumerate()
                .max_by_key(|(_, x)| x.0)
                .map(|(idx, _)| idx)?;
            if active[pos_max].0 > e {
                let (_, victim, vr) = active.swap_remove(pos_max);
                reg_of[victim] = None;
                spill_idx[victim] = Some(*next_spill);
                *next_spill += 1;
                active.push((e, v, vr));
                Some(vr)
            } else {
                None
            }
        };

        let assigned = if !crosses_call && let Some(r) = free_caller.pop() {
            active_caller.push((e, v, r));
            Some(r)
        } else if let Some(r) = free_callee.pop() {
            active_callee.push((e, v, r));
            used_callee_set.insert(r);
            Some(r)
        } else if !crosses_call && !cfg.caller_saved.is_empty() {
            spill_from(
                &mut active_caller,
                &mut reg_of,
                &mut spill_idx,
                &mut next_spill,
            )
        } else {
            spill_from(
                &mut active_callee,
                &mut reg_of,
                &mut spill_idx,
                &mut next_spill,
            )
        };

        if let Some(r) = assigned {
            reg_of[v] = Some(r);
        } else {
            spill_idx[v] = Some(next_spill);
            next_spill += 1;
        }
    }

    let locs = (0..n)
        .map(|v| {
            if let Some(r) = reg_of[v] {
                RegLoc::Reg(r)
            } else {
                RegLoc::Stack(spill_idx[v].unwrap())
            }
        })
        .collect();

    RegAllocPlan {
        locs,
        used_callee: used_callee_set.into_iter().collect(),
        spill_count: next_spill,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyOp {
    SaveToTemp { src: RegLoc, tmp_idx: usize },
    RegMove { dst: u8, src: u8 },
    LoadStack { dst: u8, slot: usize },
    StoreTempToStack { slot: usize, tmp_idx: usize },
}

/// Resolves simultaneous `(dst, src)` transfers (with pairwise distinct `dst`) without clobbering
/// sources, breaking register cycles with `scratch_reg` and staging stack-to-stack moves via `tmp_idx`.
pub(crate) fn plan_parallel_copies(pairs: &[(RegLoc, RegLoc)], scratch_reg: u8) -> Vec<CopyOp> {
    let mut reg_moves: Vec<(u8, u8)> = Vec::new();
    let mut s2r: Vec<(u8, usize)> = Vec::new();
    let mut s2s: Vec<(usize, RegLoc)> = Vec::new();

    for &(dst, src) in pairs {
        if dst == src {
            continue;
        }
        match dst {
            RegLoc::Reg(dr) => match src {
                RegLoc::Reg(sr) => reg_moves.push((dr, sr)),
                RegLoc::Stack(so) => s2r.push((dr, so)),
            },
            RegLoc::Stack(doff) => s2s.push((doff, src)),
        }
    }

    let mut ops = Vec::with_capacity(pairs.len() * 2);
    for (i, &(_, src)) in s2s.iter().enumerate() {
        ops.push(CopyOp::SaveToTemp { src, tmp_idx: i });
    }

    while !reg_moves.is_empty() {
        if let Some(idx) = (0..reg_moves.len())
            .find(|&idx| !reg_moves.iter().any(|&(_, sr)| sr == reg_moves[idx].0))
        {
            let (dr, sr) = reg_moves.swap_remove(idx);
            ops.push(CopyOp::RegMove { dst: dr, src: sr });
        } else {
            let (dr, sr) = reg_moves.pop().unwrap();
            ops.push(CopyOp::RegMove {
                dst: scratch_reg,
                src: sr,
            });
            let mut cur = sr;
            while cur != dr {
                let pos = reg_moves
                    .iter()
                    .position(|&(d, _)| d == cur)
                    .expect("parallel copy cycle must close");
                let (d, s) = reg_moves.swap_remove(pos);
                ops.push(CopyOp::RegMove { dst: d, src: s });
                cur = s;
            }
            ops.push(CopyOp::RegMove {
                dst: dr,
                src: scratch_reg,
            });
        }
    }

    for (dr, so) in s2r {
        ops.push(CopyOp::LoadStack { dst: dr, slot: so });
    }
    for (i, (doff, _)) in s2s.into_iter().enumerate() {
        ops.push(CopyOp::StoreTempToStack {
            slot: doff,
            tmp_idx: i,
        });
    }
    ops
}

pub(crate) const TAG_STRING: u32 = 0x5354_5200; // "STR\0"
pub(crate) const TAG_CLOSURE: u32 = 0x434C_4F53; // "CLOS"

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeCodeMetrics {
    pub total_insns: usize,
    pub mem_insns: usize,
    pub branch_insns: usize,
}

/// Counts total, load/store, and branch instructions in an AArch64 4-byte fixed-width `.text` section.
#[must_use]
pub fn measure_aarch64_text_metrics(text: &[u8]) -> NativeCodeMetrics {
    let mut metrics = NativeCodeMetrics::default();
    for &chunk in text.as_chunks::<4>().0 {
        let insn = u32::from_le_bytes(chunk);
        metrics.total_insns += 1;
        if is_aarch64_mem_insn(insn) {
            metrics.mem_insns += 1;
        } else if is_aarch64_branch_insn(insn) {
            metrics.branch_insns += 1;
        }
    }
    metrics
}

fn is_aarch64_mem_insn(insn: u32) -> bool {
    // A64 Loads and Stores occupy op0 bits [27:25] == x1x0 (bit 27 set, bit 25 clear).
    (insn & 0x0A00_0000) == 0x0800_0000
}

fn is_aarch64_branch_insn(insn: u32) -> bool {
    // B / BL (unconditional immediate)
    (insn & 0x7C00_0000) == 0x1400_0000
        // B.cond (conditional immediate)
        || (insn & 0xFE00_0000) == 0x5400_0000
        // CBZ / CBNZ (compare and branch)
        || (insn & 0x7E00_0000) == 0x3400_0000
        // TBZ / TBNZ (test and branch)
        || (insn & 0x7E00_0000) == 0x3600_0000
        // BR / BLR / RET (unconditional register)
        || (insn & 0xFE00_0000) == 0xD600_0000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeOsKind {
    Darwin,
    LinuxGnu,
    LinuxMusl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelocKind {
    Aarch64Call26,
    Aarch64Jump26,
    Aarch64AdrpAddPage21,
    X86CallRel32,
    X86JmpRel32,
    X86LeaRipRel32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelocTarget {
    Rodata(usize),
    Data(usize),
    Func(String),
}

#[derive(Debug, Clone)]
pub struct NativeReloc {
    pub offset: usize,
    pub kind: RelocKind,
    pub target: RelocTarget,
}

#[derive(Debug, Clone)]
pub struct NativeSymbol {
    pub name: String,
    pub offset: usize,
    pub is_global: bool,
}

#[derive(Debug, Clone)]
pub struct NativeObject {
    pub text: Vec<u8>,
    pub rodata: Vec<u8>,
    pub data_size: usize,
    pub symbols: Vec<NativeSymbol>,
    pub relocs: Vec<NativeReloc>,
    pub extern_imports: Vec<String>,
    pub entry_offset: Option<usize>,
}

pub struct RodataPool {
    pub bytes: Vec<u8>,
    pub offsets: BTreeMap<String, usize>,
}

impl RodataPool {
    pub fn collect(program: &SsaProgram) -> Self {
        let mut bytes = Vec::new();
        let mut offsets = BTreeMap::new();
        for func in &program.funcs {
            for bb in &func.blocks {
                for inst in &bb.insts {
                    if let SsaInst::ConstStr { text, .. } = inst
                        && !offsets.contains_key(text)
                    {
                        let off = bytes.len();
                        offsets.insert(text.clone(), off);
                        // Header: [rc=i32::MAX, tag=TAG_STRING, byte_len, 0] + UTF-8 + 8-byte pad
                        bytes.extend_from_slice(&i32::MAX.to_le_bytes());
                        bytes.extend_from_slice(&TAG_STRING.to_le_bytes());
                        let raw = text.as_bytes();
                        bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
                        bytes.extend_from_slice(&0u32.to_le_bytes());
                        bytes.extend_from_slice(raw);
                        while !bytes.len().is_multiple_of(8) {
                            bytes.push(0);
                        }
                    }
                }
            }
        }
        Self { bytes, offsets }
    }
}

pub fn emit_native(
    program: &SsaProgram,
    target: TargetTriple,
    emit: EmitKind,
) -> Result<Vec<u8>, LowerError> {
    let as_exe = match emit {
        EmitKind::Auto | EmitKind::Exe => true,
        EmitKind::Obj => false,
    };
    match target {
        TargetTriple::Aarch64AppleDarwin => {
            let obj = aarch64::emit_aarch64_program(program, NativeOsKind::Darwin, as_exe)?;
            if as_exe {
                Ok(macho::emit_macho_exe(&obj))
            } else {
                Ok(macho::emit_macho_obj(&obj))
            }
        }
        TargetTriple::Aarch64UnknownLinuxGnu => {
            let obj = aarch64::emit_aarch64_program(program, NativeOsKind::LinuxGnu, as_exe)?;
            if as_exe {
                Ok(elf::emit_elf_exe(
                    &obj,
                    elf::ElfMachine::Aarch64,
                    NativeOsKind::LinuxGnu,
                ))
            } else {
                Ok(elf::emit_elf_obj(
                    &obj,
                    elf::ElfMachine::Aarch64,
                    NativeOsKind::LinuxGnu,
                ))
            }
        }
        TargetTriple::X86_64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxMusl => {
            let os = if target == TargetTriple::X86_64UnknownLinuxMusl {
                NativeOsKind::LinuxMusl
            } else {
                NativeOsKind::LinuxGnu
            };
            let obj = x86_64::emit_x86_64_program(program, os, as_exe)?;
            if as_exe {
                Ok(elf::emit_elf_exe(&obj, elf::ElfMachine::X86_64, os))
            } else {
                Ok(elf::emit_elf_obj(&obj, elf::ElfMachine::X86_64, os))
            }
        }
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => Err(LowerError::new("not a native target")),
    }
}

/// Pure-Rust SHA-256 used for ad-hoc Mach-O `LC_CODE_SIGNATURE` CodeDirectory hashes.
pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut digest = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}
