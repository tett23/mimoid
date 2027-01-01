use super::{NativeObject, NativeOsKind, RelocKind, RelocTarget};
use mimoid_ir::sym::SymMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfMachine {
    Aarch64 = 183,
    X86_64 = 62,
}

const ET_REL: u16 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_NOTE: u32 = 4;
const PT_GNU_STACK: u32 = 0x6474_E551;

const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_HASH: u32 = 5;
const SHT_DYNAMIC: u32 = 6;
const SHT_NOTE: u32 = 7;
const SHT_DYNSYM: u32 = 11;

const SHF_WRITE: u64 = 0x1;
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;
const SHF_INFO_LINK: u64 = 0x40;

const R_X86_64_PC32: u32 = 2;
const R_X86_64_PLT32: u32 = 4;
const R_AARCH64_ADR_PREL_PG_HI21: u32 = 275;
const R_AARCH64_ADD_ABS_LO12_NC: u32 = 277;
const R_AARCH64_LDST64_ABS_LO12_NC: u32 = 286;
const R_AARCH64_JUMP26: u32 = 282;
const R_AARCH64_CALL26: u32 = 283;

const EXEC_VM_BASE: u64 = 0x0040_0000;
const EXEC_PAGE_ALIGN: usize = 0x10000; // safe for 4K and 64K Linux kernels

/// Emits a standalone static ELF64 executable (`ET_EXEC`) requiring zero dynamic linker or libc.
pub fn emit_elf_exe(obj: &NativeObject, machine: ElfMachine, os: NativeOsKind) -> Vec<u8> {
    let mut text = obj.text.clone();
    let note = build_target_note(os);

    let phnum: u16 = 4; // PT_LOAD(RX), PT_LOAD(RW), PT_NOTE, PT_GNU_STACK
    let hdr_end = 64 + usize::from(phnum) * 56;
    let text_off = align_up(hdr_end, 16);
    let rodata_off = align_up(text_off + text.len(), 16);
    let note_off = align_up(rodata_off + obj.rodata.len(), 4);
    let rx_end = note_off + note.len();

    let data_off = align_up(rx_end, EXEC_PAGE_ALIGN);
    let data_len = obj.data_size.max(8);

    let text_vm = EXEC_VM_BASE + text_off as u64;
    let rodata_vm = EXEC_VM_BASE + rodata_off as u64;
    let data_vm = EXEC_VM_BASE + data_off as u64;

    let mut sym_vm: SymMap<u64> = SymMap::with_capacity(obj.symbols.len());
    for s in &obj.symbols {
        sym_vm.insert(&s.name, text_vm + s.offset as u64);
    }

    for r in &obj.relocs {
        let insn_vm = text_vm + r.offset as u64;
        let target_vm = match &r.target {
            RelocTarget::Rodata(off) => rodata_vm + *off as u64,
            RelocTarget::Data(off) => data_vm + *off as u64,
            RelocTarget::Func(name) => sym_vm
                .get(name)
                .copied()
                .unwrap_or_else(|| panic!("the executable calls the undefined function '{name}'")),
        };
        patch_exec_reloc(machine, &mut text, r.offset, r.kind, insn_vm, target_vm);
    }

    // Minimal section headers for clean disassembly/inspection tools (objdump / readelf).
    let mut shstrtab = vec![0u8];
    let sh_text_name = push_cstr(&mut shstrtab, ".text");
    let sh_rodata_name = push_cstr(&mut shstrtab, ".rodata");
    let sh_data_name = push_cstr(&mut shstrtab, ".data");
    let sh_note_name = push_cstr(&mut shstrtab, ".note.mimoid.target");
    let sh_shstrtab_name = push_cstr(&mut shstrtab, ".shstrtab");

    let shstrtab_off = data_off + data_len;
    let shoff = align_up(shstrtab_off + shstrtab.len(), 8);
    let shnum: u16 = 6; // null, .text, .rodata, .data, .note, .shstrtab
    let total_size = shoff + usize::from(shnum) * 64;

    let mut out = vec![0u8; total_size];
    let entry_vm = text_vm + obj.entry_offset.unwrap_or(0) as u64;
    write_ehdr(
        &mut out,
        ET_EXEC,
        machine as u16,
        entry_vm,
        64,
        shoff as u64,
        phnum,
        shnum,
        5,
    );

    // Phdr 0: PT_LOAD (RX)
    write_phdr(
        &mut out,
        64,
        PT_LOAD,
        5,
        0,
        EXEC_VM_BASE,
        rx_end as u64,
        rx_end as u64,
        EXEC_PAGE_ALIGN as u64,
    );
    // Phdr 1: PT_LOAD (RW)
    write_phdr(
        &mut out,
        64 + 56,
        PT_LOAD,
        6,
        data_off as u64,
        data_vm,
        data_len as u64,
        data_len as u64,
        EXEC_PAGE_ALIGN as u64,
    );
    // Phdr 2: PT_NOTE
    write_phdr(
        &mut out,
        64 + 112,
        PT_NOTE,
        4,
        note_off as u64,
        EXEC_VM_BASE + note_off as u64,
        note.len() as u64,
        note.len() as u64,
        4,
    );
    write_gnu_stack(&mut out, 64 + 168);

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    if !obj.rodata.is_empty() {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }
    out[note_off..note_off + note.len()].copy_from_slice(&note);
    out[shstrtab_off..shstrtab_off + shstrtab.len()].copy_from_slice(&shstrtab);

    // Section headers
    write_shdr(
        &mut out,
        shoff + 64,
        sh_text_name,
        SHT_PROGBITS,
        SHF_ALLOC | SHF_EXECINSTR,
        text_vm,
        text_off as u64,
        text.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 128,
        sh_rodata_name,
        SHT_PROGBITS,
        SHF_ALLOC,
        rodata_vm,
        rodata_off as u64,
        obj.rodata.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 192,
        sh_data_name,
        SHT_PROGBITS,
        SHF_WRITE | SHF_ALLOC,
        data_vm,
        data_off as u64,
        data_len as u64,
        0,
        0,
        8,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 256,
        sh_note_name,
        SHT_NOTE,
        SHF_ALLOC,
        EXEC_VM_BASE + note_off as u64,
        note_off as u64,
        note.len() as u64,
        0,
        0,
        4,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 320,
        sh_shstrtab_name,
        SHT_STRTAB,
        0,
        0,
        shstrtab_off as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    );

    out
}

/// Emits a self-contained ELF64 shared object (`.so` / `ET_DYN`).
pub fn emit_elf_dylib(obj: &NativeObject, machine: ElfMachine, os: NativeOsKind) -> Vec<u8> {
    let mut text = obj.text.clone();
    // A call to a function outside the library goes through a stub, which jumps to the address
    // that the dynamic linker writes to the slot of the function.
    let imports = &obj.extern_imports;
    let stubs_off = align_up(text.len(), 16);
    if !imports.is_empty() {
        text.resize(stubs_off + imports.len() * IMPORT_STUB_BYTES, 0);
    }
    let note = build_target_note(os);

    let phnum: u16 = 5; // PT_LOAD(RX), PT_LOAD(RW), PT_DYNAMIC, PT_NOTE, PT_GNU_STACK
    let hdr_end = 64 + usize::from(phnum) * 56;
    let text_off = align_up(hdr_end, 16);
    let rodata_off = align_up(text_off + text.len(), 16);
    let note_off = align_up(rodata_off + obj.rodata.len(), 4);

    let mut dynstr = vec![0u8];
    let exported: Vec<(&str, usize)> = obj
        .symbols
        .iter()
        .filter(|s| s.is_global)
        .map(|s| (s.name.as_str(), s.offset))
        .collect();
    let mut name_offs = Vec::with_capacity(imports.len() + exported.len());
    for name in imports {
        name_offs.push(push_cstr(&mut dynstr, name));
    }
    for (name, _) in &exported {
        name_offs.push(push_cstr(&mut dynstr, name));
    }

    // The null symbol, the imports and the exports.
    let first_export = 1 + imports.len();
    let dynsym_count = first_export + exported.len();
    let dynsym_off = align_up(note_off + note.len(), 8);
    let dynsym_len = dynsym_count * 24;
    let dynstr_off = dynsym_off + dynsym_len;
    let nbucket = exported.len().max(1);
    let nchain = dynsym_count;
    let hash_off = align_up(dynstr_off + dynstr.len(), 4);
    let hash_len = (2 + nbucket + nchain) * 4;
    let rela_off = align_up(hash_off + hash_len, 8);
    let rela_len = imports.len() * 24;
    let rx_end = rela_off + rela_len;

    let data_off = align_up(rx_end, EXEC_PAGE_ALIGN);
    let data_len = align_up(obj.data_size.max(8), 8);
    let dynamic_off = data_off + data_len;
    let mut dyn_entries = vec![
        (4u64, hash_off as u64),      // DT_HASH
        (5u64, dynstr_off as u64),    // DT_STRTAB
        (6u64, dynsym_off as u64),    // DT_SYMTAB
        (10u64, dynstr.len() as u64), // DT_STRSZ
        (11u64, 24u64),               // DT_SYMENT
    ];
    if !imports.is_empty() {
        dyn_entries.extend([
            (7u64, rela_off as u64), // DT_RELA
            (8u64, rela_len as u64), // DT_RELASZ
            (9u64, 24u64),           // DT_RELAENT
        ]);
    }
    dyn_entries.push((0, 0)); // DT_NULL
    let dynamic_len = dyn_entries.len() * 16;
    let slots_off = dynamic_off + dynamic_len;
    let rw_end = slots_off + imports.len() * 8;

    let vm_base = 0u64;
    let text_vm = vm_base + text_off as u64;
    let rodata_vm = vm_base + rodata_off as u64;
    let dynsym_vm = vm_base + dynsym_off as u64;
    let dynstr_vm = vm_base + dynstr_off as u64;
    let hash_vm = vm_base + hash_off as u64;
    let data_vm = vm_base + data_off as u64;
    let dynamic_vm = vm_base + dynamic_off as u64;

    let mut sym_vm: SymMap<u64> = SymMap::with_capacity(obj.symbols.len());
    for s in &obj.symbols {
        sym_vm.insert(&s.name, text_vm + s.offset as u64);
    }
    for (i, name) in imports.iter().enumerate() {
        let off = stubs_off + i * IMPORT_STUB_BYTES;
        let stub_vm = text_vm + off as u64;
        let slot_vm = vm_base + (slots_off + i * 8) as u64;
        text[off..off + IMPORT_STUB_BYTES].copy_from_slice(&import_stub(machine, stub_vm, slot_vm));
        sym_vm.insert(name, stub_vm);
    }
    for r in &obj.relocs {
        let insn_vm = text_vm + r.offset as u64;
        let target_vm = match &r.target {
            RelocTarget::Rodata(off) => rodata_vm + *off as u64,
            RelocTarget::Data(off) => data_vm + *off as u64,
            RelocTarget::Func(name) => sym_vm
                .get(name)
                .copied()
                .unwrap_or_else(|| panic!("the library calls the undefined function '{name}'")),
        };
        patch_exec_reloc(machine, &mut text, r.offset, r.kind, insn_vm, target_vm);
    }

    // SysV hash table
    let mut hash_words = vec![0u32; 2 + nbucket + nchain];
    hash_words[0] = nbucket as u32;
    hash_words[1] = nchain as u32;
    let buckets_start = 2usize;
    let chains_start = 2 + nbucket;
    for (idx, (name, _)) in exported.iter().enumerate() {
        let sym_idx = (first_export + idx) as u32;
        let bucket = (elf_hash(name.as_bytes()) as usize) % nbucket;
        let old = hash_words[buckets_start + bucket];
        hash_words[buckets_start + bucket] = sym_idx;
        hash_words[chains_start + sym_idx as usize] = old;
    }

    let mut shstrtab = vec![0u8];
    let sh_text_name = push_cstr(&mut shstrtab, ".text");
    let sh_rodata_name = push_cstr(&mut shstrtab, ".rodata");
    let sh_note_name = push_cstr(&mut shstrtab, ".note.mimoid.target");
    let sh_dynsym_name = push_cstr(&mut shstrtab, ".dynsym");
    let sh_dynstr_name = push_cstr(&mut shstrtab, ".dynstr");
    let sh_hash_name = push_cstr(&mut shstrtab, ".hash");
    let sh_data_name = push_cstr(&mut shstrtab, ".data");
    let sh_dynamic_name = push_cstr(&mut shstrtab, ".dynamic");
    let sh_shstrtab_name = push_cstr(&mut shstrtab, ".shstrtab");

    let shstrtab_off = rw_end;
    let shoff = align_up(shstrtab_off + shstrtab.len(), 8);
    let shnum: u16 = 10; // null + 9 sections
    let total_size = shoff + usize::from(shnum) * 64;

    let mut out = vec![0u8; total_size];
    write_ehdr(
        &mut out,
        ET_DYN,
        machine as u16,
        0,
        64,
        shoff as u64,
        phnum,
        shnum,
        9,
    );

    write_phdr(
        &mut out,
        64,
        PT_LOAD,
        5,
        0,
        vm_base,
        rx_end as u64,
        rx_end as u64,
        EXEC_PAGE_ALIGN as u64,
    );
    write_phdr(
        &mut out,
        64 + 56,
        PT_LOAD,
        6,
        data_off as u64,
        data_vm,
        (rw_end - data_off) as u64,
        (rw_end - data_off) as u64,
        EXEC_PAGE_ALIGN as u64,
    );
    write_phdr(
        &mut out,
        64 + 112,
        PT_DYNAMIC,
        6,
        dynamic_off as u64,
        dynamic_vm,
        dynamic_len as u64,
        dynamic_len as u64,
        8,
    );
    write_phdr(
        &mut out,
        64 + 168,
        PT_NOTE,
        4,
        note_off as u64,
        vm_base + note_off as u64,
        note.len() as u64,
        note.len() as u64,
        4,
    );
    write_gnu_stack(&mut out, 64 + 224);

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    if !obj.rodata.is_empty() {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }
    out[note_off..note_off + note.len()].copy_from_slice(&note);

    let glob_dat: u64 = match machine {
        ElfMachine::Aarch64 => 1025, // R_AARCH64_GLOB_DAT
        ElfMachine::X86_64 => 6,     // R_X86_64_GLOB_DAT
    };
    for (i, name_off) in name_offs[..imports.len()].iter().enumerate() {
        let sym = 1 + i;
        let base = dynsym_off + sym * 24;
        out[base..base + 4].copy_from_slice(&name_off.to_le_bytes());
        out[base + 4] = 0x12; // STB_GLOBAL | STT_FUNC, and SHN_UNDEF
        let rela = rela_off + i * 24;
        let slot_vm = vm_base + (slots_off + i * 8) as u64;
        out[rela..rela + 8].copy_from_slice(&slot_vm.to_le_bytes());
        out[rela + 8..rela + 16].copy_from_slice(&(((sym as u64) << 32) | glob_dat).to_le_bytes());
    }
    for (idx, ((_, sym_off), &name_off)) in
        exported.iter().zip(&name_offs[imports.len()..]).enumerate()
    {
        let base = dynsym_off + (first_export + idx) * 24;
        out[base..base + 4].copy_from_slice(&name_off.to_le_bytes());
        out[base + 4] = 0x12; // STB_GLOBAL | STT_FUNC
        out[base + 5] = 0;
        out[base + 6..base + 8].copy_from_slice(&1u16.to_le_bytes()); // .text
        out[base + 8..base + 16].copy_from_slice(&(text_vm + *sym_off as u64).to_le_bytes());
        out[base + 16..base + 24].copy_from_slice(&0u64.to_le_bytes());
    }
    out[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);
    for (i, w) in hash_words.iter().enumerate() {
        let off = hash_off + i * 4;
        out[off..off + 4].copy_from_slice(&w.to_le_bytes());
    }

    for (i, (tag, val)) in dyn_entries.iter().enumerate() {
        let b = dynamic_off + i * 16;
        out[b..b + 8].copy_from_slice(&tag.to_le_bytes());
        out[b + 8..b + 16].copy_from_slice(&val.to_le_bytes());
    }
    out[shstrtab_off..shstrtab_off + shstrtab.len()].copy_from_slice(&shstrtab);

    write_shdr(
        &mut out,
        shoff + 64,
        sh_text_name,
        SHT_PROGBITS,
        SHF_ALLOC | SHF_EXECINSTR,
        text_vm,
        text_off as u64,
        text.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 128,
        sh_rodata_name,
        SHT_PROGBITS,
        SHF_ALLOC,
        rodata_vm,
        rodata_off as u64,
        obj.rodata.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 192,
        sh_note_name,
        SHT_NOTE,
        SHF_ALLOC,
        vm_base + note_off as u64,
        note_off as u64,
        note.len() as u64,
        0,
        0,
        4,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 256,
        sh_dynsym_name,
        SHT_DYNSYM,
        SHF_ALLOC,
        dynsym_vm,
        dynsym_off as u64,
        dynsym_len as u64,
        5, // sh_link -> .dynstr
        1,
        8,
        24,
    );
    write_shdr(
        &mut out,
        shoff + 320,
        sh_dynstr_name,
        SHT_STRTAB,
        SHF_ALLOC,
        dynstr_vm,
        dynstr_off as u64,
        dynstr.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 384,
        sh_hash_name,
        SHT_HASH,
        SHF_ALLOC,
        hash_vm,
        hash_off as u64,
        hash_len as u64,
        4, // sh_link -> .dynsym
        0,
        4,
        4,
    );
    write_shdr(
        &mut out,
        shoff + 448,
        sh_data_name,
        SHT_PROGBITS,
        SHF_WRITE | SHF_ALLOC,
        data_vm,
        data_off as u64,
        data_len as u64,
        0,
        0,
        8,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 512,
        sh_dynamic_name,
        SHT_DYNAMIC,
        SHF_WRITE | SHF_ALLOC,
        dynamic_vm,
        dynamic_off as u64,
        dynamic_len as u64,
        5,
        0,
        8,
        16,
    );
    write_shdr(
        &mut out,
        shoff + 576,
        sh_shstrtab_name,
        SHT_STRTAB,
        0,
        0,
        shstrtab_off as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    );
    out
}

/// Bytes of the code that `import_stub` returns.
const IMPORT_STUB_BYTES: usize = 16;

/// The code at `stub_vm` that jumps to the address in the slot at `slot_vm`.
fn import_stub(machine: ElfMachine, stub_vm: u64, slot_vm: u64) -> [u8; IMPORT_STUB_BYTES] {
    let mut stub = [0u8; IMPORT_STUB_BYTES];
    match machine {
        ElfMachine::Aarch64 => {
            let pages = ((slot_vm >> 12) as u32).wrapping_sub((stub_vm >> 12) as u32);
            let words = [
                0x9000_0010 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5), // adrp x16
                0xF940_0211 | (((slot_vm & 0xFFF) as u32 >> 3) << 10), // ldr x17, [x16, #lo12]
                0xD61F_0220,                                           // br x17
                0xD420_0000,                                           // brk #0
            ];
            for (bytes, word) in stub.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                *bytes = u32::to_le_bytes(word);
            }
        }
        ElfMachine::X86_64 => {
            stub.fill(0xCC); // int3
            stub[..2].copy_from_slice(&[0xFF, 0x25]); // jmp *slot(%rip)
            let next = stub_vm + 6;
            stub[2..6].copy_from_slice(&(slot_vm.wrapping_sub(next) as u32).to_le_bytes());
        }
    }
    stub
}

fn elf_hash(name: &[u8]) -> u32 {
    let mut h = 0u32;
    for &b in name {
        h = (h << 4).wrapping_add(u32::from(b));
        let g = h & 0xF000_0000;
        if g != 0 {
            h ^= g >> 24;
        }
        h &= !g;
    }
    h
}

/// Emits an ELF64 relocatable object file (`.o` / `ET_REL`).
pub fn emit_elf_obj(obj: &NativeObject, machine: ElfMachine, os: NativeOsKind) -> Vec<u8> {
    let mut text = obj.text.clone();
    let note = build_target_note(os);

    let mut sym_map: SymMap<usize> = SymMap::with_capacity(obj.symbols.len());
    for s in &obj.symbols {
        sym_map.insert(&s.name, s.offset);
    }

    // Section indices:
    // 0: NULL
    // 1: .text
    // 2: .rodata
    // 3: .data
    // 4: .note.mimoid.target
    // 5: .note.GNU-stack
    // 6: .rela.text
    // 7: .symtab
    // 8: .strtab
    // 9: .shstrtab
    let mut strtab = vec![0u8];
    struct ElfSym {
        name: u32,
        info: u8,
        shndx: u16,
        value: u64,
    }
    let mut syms = vec![
        ElfSym {
            name: 0,
            info: 0,
            shndx: 0,
            value: 0,
        }, // 0: null
        ElfSym {
            name: 0,
            info: 3,
            shndx: 1,
            value: 0,
        }, // 1: STT_SECTION .text
        ElfSym {
            name: 0,
            info: 3,
            shndx: 2,
            value: 0,
        }, // 2: STT_SECTION .rodata
        ElfSym {
            name: 0,
            info: 3,
            shndx: 3,
            value: 0,
        }, // 3: STT_SECTION .data
    ];
    let mut sym_idx_map: SymMap<u32> =
        SymMap::with_capacity(obj.symbols.len() + obj.extern_imports.len());

    // Local symbols first (ELF requirement: sh_info = first global symbol index).
    for s in obj.symbols.iter().filter(|s| !s.is_global) {
        let idx = syms.len() as u32;
        sym_idx_map.insert(&s.name, idx);
        syms.push(ElfSym {
            name: push_cstr(&mut strtab, &s.name),
            info: 0x02, // STB_LOCAL | STT_FUNC
            shndx: 1,
            value: s.offset as u64,
        });
    }
    let first_global = syms.len() as u32;
    for s in obj.symbols.iter().filter(|s| s.is_global) {
        let idx = syms.len() as u32;
        sym_idx_map.insert(&s.name, idx);
        syms.push(ElfSym {
            name: push_cstr(&mut strtab, &s.name),
            info: 0x12, // STB_GLOBAL | STT_FUNC
            shndx: 1,
            value: s.offset as u64,
        });
    }
    for imp in &obj.extern_imports {
        let idx = syms.len() as u32;
        sym_idx_map.insert(imp, idx);
        syms.push(ElfSym {
            name: push_cstr(&mut strtab, imp),
            info: 0x10, // STB_GLOBAL | STT_NOTYPE
            shndx: 0,
            value: 0,
        });
    }

    // Build ELF64 Rela entries (patching internal text-to-text calls directly).
    let mut relas: Vec<(u64, u64, i64)> = Vec::new();
    let use_pc32_only = os == NativeOsKind::LinuxMusl;
    for r in &obj.relocs {
        match r.kind {
            RelocKind::Aarch64Call26 | RelocKind::Aarch64Jump26 => {
                if let RelocTarget::Func(name) = &r.target {
                    if let Some(&target_off) = sym_map.get(name) {
                        let diff_words = (target_off as isize - r.offset as isize) >> 2;
                        patch_arm64_b26(&mut text, r.offset, diff_words as i32);
                    } else if let Some(&sidx) = sym_idx_map.get(name) {
                        let rtype = if r.kind == RelocKind::Aarch64Call26 {
                            R_AARCH64_CALL26
                        } else {
                            R_AARCH64_JUMP26
                        };
                        relas.push((r.offset as u64, ((sidx as u64) << 32) | u64::from(rtype), 0));
                    }
                }
            }
            RelocKind::Aarch64AdrpAddPage21 | RelocKind::Aarch64AdrpLdrPage21 => {
                let (sec_sym, addend) = match &r.target {
                    RelocTarget::Rodata(off) => (2u64, *off as i64),
                    RelocTarget::Data(off) => (3u64, *off as i64),
                    RelocTarget::Func(name) => {
                        let Some(&sidx) = sym_idx_map.get(name) else {
                            continue;
                        };
                        (u64::from(sidx), 0i64)
                    }
                };
                let lo12 = if r.kind == RelocKind::Aarch64AdrpLdrPage21 {
                    R_AARCH64_LDST64_ABS_LO12_NC
                } else {
                    R_AARCH64_ADD_ABS_LO12_NC
                };
                relas.push((
                    r.offset as u64,
                    (sec_sym << 32) | u64::from(R_AARCH64_ADR_PREL_PG_HI21),
                    addend,
                ));
                relas.push((
                    (r.offset + 4) as u64,
                    (sec_sym << 32) | u64::from(lo12),
                    addend,
                ));
            }
            RelocKind::X86CallRel32 | RelocKind::X86JmpRel32 => {
                if let RelocTarget::Func(name) = &r.target {
                    if let Some(&target_off) = sym_map.get(name) {
                        let rel = target_off as isize - (r.offset as isize + 4);
                        text[r.offset..r.offset + 4].copy_from_slice(&(rel as i32).to_le_bytes());
                    } else if let Some(&sidx) = sym_idx_map.get(name) {
                        let rtype = if use_pc32_only {
                            R_X86_64_PC32
                        } else {
                            R_X86_64_PLT32
                        };
                        relas.push((
                            r.offset as u64,
                            ((sidx as u64) << 32) | u64::from(rtype),
                            -4,
                        ));
                    }
                }
            }
            RelocKind::X86LeaRipRel32 | RelocKind::X86CmpRipRel32 => {
                let adj = if r.kind == RelocKind::X86CmpRipRel32 {
                    5i64
                } else {
                    4i64
                };
                let (sec_sym, addend) = match &r.target {
                    RelocTarget::Rodata(off) => (2u64, *off as i64 - adj),
                    RelocTarget::Data(off) => (3u64, *off as i64 - adj),
                    RelocTarget::Func(name) => {
                        let Some(&sidx) = sym_idx_map.get(name) else {
                            continue;
                        };
                        (u64::from(sidx), -adj)
                    }
                };
                relas.push((
                    r.offset as u64,
                    (sec_sym << 32) | u64::from(R_X86_64_PC32),
                    addend,
                ));
            }
        }
    }

    let mut shstrtab = vec![0u8];
    let n_text = push_cstr(&mut shstrtab, ".text");
    let n_rodata = push_cstr(&mut shstrtab, ".rodata");
    let n_data = push_cstr(&mut shstrtab, ".data");
    let n_note = push_cstr(&mut shstrtab, ".note.mimoid.target");
    let n_stack = push_cstr(&mut shstrtab, ".note.GNU-stack");
    let n_rela = push_cstr(&mut shstrtab, ".rela.text");
    let n_symtab = push_cstr(&mut shstrtab, ".symtab");
    let n_strtab = push_cstr(&mut shstrtab, ".strtab");
    let n_shstrtab = push_cstr(&mut shstrtab, ".shstrtab");

    let text_off = 64usize;
    let rodata_off = align_up(text_off + text.len(), 16);
    let data_off = align_up(rodata_off + obj.rodata.len(), 8);
    let note_off = align_up(data_off + obj.data_size, 4);
    let rela_off = align_up(note_off + note.len(), 8);
    let symtab_off = rela_off + relas.len() * 24;
    let strtab_off = symtab_off + syms.len() * 24;
    let shstrtab_off = strtab_off + strtab.len();
    let shoff = align_up(shstrtab_off + shstrtab.len(), 8);
    let shnum: u16 = 10;
    let total_size = shoff + usize::from(shnum) * 64;

    let mut out = vec![0u8; total_size];
    write_ehdr(
        &mut out,
        ET_REL,
        machine as u16,
        0,
        0,
        shoff as u64,
        0,
        shnum,
        9,
    );

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    if !obj.rodata.is_empty() {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }
    out[note_off..note_off + note.len()].copy_from_slice(&note);
    for (i, (off, info, addend)) in relas.iter().enumerate() {
        let p = rela_off + i * 24;
        out[p..p + 8].copy_from_slice(&off.to_le_bytes());
        out[p + 8..p + 16].copy_from_slice(&info.to_le_bytes());
        out[p + 16..p + 24].copy_from_slice(&addend.to_le_bytes());
    }
    for (i, s) in syms.iter().enumerate() {
        let p = symtab_off + i * 24;
        out[p..p + 4].copy_from_slice(&s.name.to_le_bytes());
        out[p + 4] = s.info;
        out[p + 6..p + 8].copy_from_slice(&s.shndx.to_le_bytes());
        out[p + 8..p + 16].copy_from_slice(&s.value.to_le_bytes());
    }
    out[strtab_off..strtab_off + strtab.len()].copy_from_slice(&strtab);
    out[shstrtab_off..shstrtab_off + shstrtab.len()].copy_from_slice(&shstrtab);

    write_shdr(
        &mut out,
        shoff + 64,
        n_text,
        SHT_PROGBITS,
        SHF_ALLOC | SHF_EXECINSTR,
        0,
        text_off as u64,
        text.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 128,
        n_rodata,
        SHT_PROGBITS,
        SHF_ALLOC,
        0,
        rodata_off as u64,
        obj.rodata.len() as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 192,
        n_data,
        SHT_PROGBITS,
        SHF_WRITE | SHF_ALLOC,
        0,
        data_off as u64,
        obj.data_size as u64,
        0,
        0,
        8,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 256,
        n_note,
        SHT_NOTE,
        0,
        0,
        note_off as u64,
        note.len() as u64,
        0,
        0,
        4,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 320,
        n_stack,
        SHT_PROGBITS,
        0,
        0,
        note_off as u64,
        0,
        0,
        0,
        1,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 384,
        n_rela,
        SHT_RELA,
        SHF_INFO_LINK,
        0,
        rela_off as u64,
        (relas.len() * 24) as u64,
        7,
        1,
        8,
        24,
    );
    write_shdr(
        &mut out,
        shoff + 448,
        n_symtab,
        SHT_SYMTAB,
        0,
        0,
        symtab_off as u64,
        (syms.len() * 24) as u64,
        8,
        first_global,
        8,
        24,
    );
    write_shdr(
        &mut out,
        shoff + 512,
        n_strtab,
        SHT_STRTAB,
        0,
        0,
        strtab_off as u64,
        strtab.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_shdr(
        &mut out,
        shoff + 576,
        n_shstrtab,
        SHT_STRTAB,
        0,
        0,
        shstrtab_off as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    );

    out
}

fn patch_exec_reloc(
    _machine: ElfMachine,
    text: &mut [u8],
    offset: usize,
    kind: RelocKind,
    insn_vm: u64,
    target_vm: u64,
) {
    match kind {
        RelocKind::Aarch64Call26 | RelocKind::Aarch64Jump26 => {
            let diff_words = (target_vm as i64 - insn_vm as i64) >> 2;
            patch_arm64_b26(text, offset, diff_words as i32);
        }
        RelocKind::Aarch64AdrpAddPage21 | RelocKind::Aarch64AdrpLdrPage21 => {
            let page_diff = ((target_vm & !0xFFF) as i64 - (insn_vm & !0xFFF) as i64) >> 12;
            let immlo = ((page_diff as u32) & 0x3) << 29;
            let immhi = (((page_diff as u32) >> 2) & 0x7_FFFF) << 5;
            let mut adrp = u32::from_le_bytes([
                text[offset],
                text[offset + 1],
                text[offset + 2],
                text[offset + 3],
            ]);
            adrp = (adrp & 0x9F00_001F) | immlo | immhi;
            text[offset..offset + 4].copy_from_slice(&adrp.to_le_bytes());

            let pageoff = (target_vm & 0xFFF) as u32;
            let lo12_imm = if kind == RelocKind::Aarch64AdrpLdrPage21 {
                pageoff >> 3
            } else {
                pageoff
            };
            let mut second = u32::from_le_bytes([
                text[offset + 4],
                text[offset + 5],
                text[offset + 6],
                text[offset + 7],
            ]);
            second = (second & 0xFFC0_03FF) | (lo12_imm << 10);
            text[offset + 4..offset + 8].copy_from_slice(&second.to_le_bytes());
        }
        RelocKind::X86CallRel32 | RelocKind::X86JmpRel32 | RelocKind::X86LeaRipRel32 => {
            let disp = (target_vm as i64) - (insn_vm as i64 + 4);
            text[offset..offset + 4].copy_from_slice(&(disp as i32).to_le_bytes());
        }
        RelocKind::X86CmpRipRel32 => {
            let disp = (target_vm as i64) - (insn_vm as i64 + 5);
            text[offset..offset + 4].copy_from_slice(&(disp as i32).to_le_bytes());
        }
    }
}

fn patch_arm64_b26(text: &mut [u8], off: usize, diff_words: i32) {
    let mut insn = u32::from_le_bytes([text[off], text[off + 1], text[off + 2], text[off + 3]]);
    insn = (insn & 0xFC00_0000) | ((diff_words as u32) & 0x03FF_FFFF);
    text[off..off + 4].copy_from_slice(&insn.to_le_bytes());
}

fn build_target_note(os: NativeOsKind) -> Vec<u8> {
    let name = b"MIMOID\0\0"; // 8 bytes (padded to 4)
    let desc: &[u8] = match os {
        NativeOsKind::LinuxGnu => b"linux-gnu\0\0\0",
        NativeOsKind::LinuxMusl => b"linux-musl\0\0",
        NativeOsKind::Darwin => b"darwin\0\0",
        NativeOsKind::WindowsGnu => b"windows-gnu\0",
        NativeOsKind::WindowsMsvc => b"windows-msvc",
    };
    let mut b = Vec::new();
    b.extend_from_slice(&(7u32).to_le_bytes()); // namesz ("MIMOID\0")
    b.extend_from_slice(&(desc.len() as u32).to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes()); // type = 1
    b.extend_from_slice(name);
    b.extend_from_slice(desc);
    b
}

#[allow(clippy::too_many_arguments)]
fn write_ehdr(
    out: &mut [u8],
    etype: u16,
    emachine: u16,
    entry: u64,
    phoff: u64,
    shoff: u64,
    phnum: u16,
    shnum: u16,
    shstrndx: u16,
) {
    out[0..16].copy_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out[16..18].copy_from_slice(&etype.to_le_bytes());
    out[18..20].copy_from_slice(&emachine.to_le_bytes());
    out[20..24].copy_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    out[24..32].copy_from_slice(&entry.to_le_bytes());
    out[32..40].copy_from_slice(&phoff.to_le_bytes());
    out[40..48].copy_from_slice(&shoff.to_le_bytes());
    out[52..54].copy_from_slice(&64u16.to_le_bytes()); // ehsize
    out[54..56].copy_from_slice(&(if phnum > 0 { 56u16 } else { 0u16 }).to_le_bytes());
    out[56..58].copy_from_slice(&phnum.to_le_bytes());
    out[58..60].copy_from_slice(&64u16.to_le_bytes()); // shentsize
    out[60..62].copy_from_slice(&shnum.to_le_bytes());
    out[62..64].copy_from_slice(&shstrndx.to_le_bytes());
}

/// Asks for a stack without execute permission. Without this header an x86_64 library asks for an
/// executable stack, and `dlopen` fails where the system refuses one.
fn write_gnu_stack(out: &mut [u8], off: usize) {
    write_phdr(out, off, PT_GNU_STACK, 6, 0, 0, 0, 0, 16);
}

#[allow(clippy::too_many_arguments)]
fn write_phdr(
    out: &mut [u8],
    off: usize,
    ptype: u32,
    flags: u32,
    fileoff: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
) {
    out[off..off + 4].copy_from_slice(&ptype.to_le_bytes());
    out[off + 4..off + 8].copy_from_slice(&flags.to_le_bytes());
    out[off + 8..off + 16].copy_from_slice(&fileoff.to_le_bytes());
    out[off + 16..off + 24].copy_from_slice(&vaddr.to_le_bytes());
    out[off + 24..off + 32].copy_from_slice(&vaddr.to_le_bytes());
    out[off + 32..off + 40].copy_from_slice(&filesz.to_le_bytes());
    out[off + 40..off + 48].copy_from_slice(&memsz.to_le_bytes());
    out[off + 48..off + 56].copy_from_slice(&align.to_le_bytes());
}

#[allow(clippy::too_many_arguments)]
fn write_shdr(
    out: &mut [u8],
    off: usize,
    name: u32,
    shtype: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    addralign: u64,
    entsize: u64,
) {
    out[off..off + 4].copy_from_slice(&name.to_le_bytes());
    out[off + 4..off + 8].copy_from_slice(&shtype.to_le_bytes());
    out[off + 8..off + 16].copy_from_slice(&flags.to_le_bytes());
    out[off + 16..off + 24].copy_from_slice(&addr.to_le_bytes());
    out[off + 24..off + 32].copy_from_slice(&offset.to_le_bytes());
    out[off + 32..off + 40].copy_from_slice(&size.to_le_bytes());
    out[off + 40..off + 44].copy_from_slice(&link.to_le_bytes());
    out[off + 44..off + 48].copy_from_slice(&info.to_le_bytes());
    out[off + 48..off + 56].copy_from_slice(&addralign.to_le_bytes());
    out[off + 56..off + 64].copy_from_slice(&entsize.to_le_bytes());
}

fn push_cstr(tab: &mut Vec<u8>, s: &str) -> u32 {
    let idx = tab.len() as u32;
    tab.extend_from_slice(s.as_bytes());
    tab.push(0);
    idx
}

fn align_up(v: usize, align: usize) -> usize {
    (v + align - 1) & !(align - 1)
}
