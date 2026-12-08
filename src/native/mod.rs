pub mod aarch64;
pub mod elf;
pub mod macho;
pub mod x86_64;

use crate::EmitKind;
use crate::TargetTriple;
use crate::mcore::LowerError;
use crate::mssa::{SsaInst, SsaProgram};
use std::collections::BTreeMap;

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
