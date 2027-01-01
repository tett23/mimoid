use std::collections::BTreeMap;

use super::symtab::{LinkState, SymbolKind};
use super::{LinkConfig, LinkError, LinkOutputKind, LinkRelocKind, LinkTargetFormat};

const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_PHDR: u32 = 6;
const PT_GNU_STACK: u32 = 0x6474_E551;
const PT_GNU_RELRO: u32 = 0x6474_E552;

const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;

const SHT_NULL: u32 = 0;
const SHT_PROGBITS: u32 = 1;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_DYNAMIC: u32 = 6;
const SHT_NOBITS: u32 = 8;
const SHT_DYNSYM: u32 = 11;
const SHT_GNU_HASH: u32 = 0x6FFF_FFF6;

const SHF_WRITE: u64 = 0x1;
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;
const SHF_INFO_LINK: u64 = 0x40;

const PAGE_ALIGN: usize = 0x10000;

fn align_up(v: usize, a: usize) -> usize {
    let a = a.max(1);
    (v + a - 1) & !(a - 1)
}

fn push_cstr(buf: &mut Vec<u8>, s: &str) -> u32 {
    let off = buf.len() as u32;
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    off
}

fn gnu_hash(name: &str) -> u32 {
    let mut h: u32 = 5381;
    for b in name.bytes() {
        h = h.wrapping_mul(33).wrapping_add(u32::from(b));
    }
    h
}

pub fn emit_elf(state: &LinkState, config: &LinkConfig) -> Result<Vec<u8>, LinkError> {
    let is_aarch64 = config.format == LinkTargetFormat::Elf64Aarch64;
    let e_machine: u16 = if is_aarch64 { 183 } else { 62 };
    let is_dynamic = config.output_kind != LinkOutputKind::StaticExecutable;
    let has_interp = config.output_kind == LinkOutputKind::DynamicExecutable;
    let e_type: u16 = if config.output_kind == LinkOutputKind::StaticExecutable {
        ET_EXEC
    } else {
        ET_DYN
    };
    let vm_base: u64 = if e_type == ET_EXEC { 0x0040_0000 } else { 0 };

    // Collect active sections by category
    let mut text_secs = Vec::new();
    let mut rodata_secs = Vec::new();
    let mut data_secs = Vec::new();
    let mut bss_secs = Vec::new();

    for sec in &state.sections {
        if !sec.is_alloc || !sec.alive || sec.folded_into.is_some() {
            continue;
        }
        if sec.is_exec {
            text_secs.push(sec.id);
        } else if !sec.is_write {
            rodata_secs.push(sec.id);
        } else if sec.data.iter().all(|&b| b == 0) && sec.name.contains("bss") {
            bss_secs.push(sec.id);
        } else {
            data_secs.push(sec.id);
        }
    }

    // Collect GOT and PLT symbol requirements
    let mut plt_syms: Vec<usize> = Vec::new();
    let mut plt_sym_set: BTreeMap<usize, usize> = BTreeMap::new();
    let mut got_syms: Vec<usize> = Vec::new();
    let mut got_sym_set: BTreeMap<usize, usize> = BTreeMap::new();

    for &sid in text_secs
        .iter()
        .chain(rodata_secs.iter())
        .chain(data_secs.iter())
    {
        for r in &state.sections[sid].relocs {
            let sym = &state.symbols[r.symbol_id];
            let is_dyn_sym = matches!(sym.kind, SymbolKind::Dynamic { .. });
            if r.kind.needs_got() {
                if let std::collections::btree_map::Entry::Vacant(e) =
                    got_sym_set.entry(r.symbol_id)
                {
                    let idx = got_syms.len();
                    e.insert(idx);
                    got_syms.push(r.symbol_id);
                }
            } else if is_dyn_sym
                && r.kind.is_call_or_branch()
                && let std::collections::btree_map::Entry::Vacant(e) =
                    plt_sym_set.entry(r.symbol_id)
            {
                let idx = plt_syms.len();
                e.insert(idx);
                plt_syms.push(r.symbol_id);
            }
        }
    }

    // Build dynamic tables when dynamic
    let mut dynstr = vec![0u8];
    let mut needed_offs = Vec::new();
    if is_dynamic {
        for lib in &state.shared_libs {
            needed_offs.push(push_cstr(&mut dynstr, lib));
        }
    }

    // dynsym: [0] = null, [1..1+imports] = plt_syms + got dynamic syms, then exports
    let mut dynsym_entries: Vec<(u32, u8, u16, u64)> = vec![(0, 0, 0, 0)];
    let mut sym_to_dynsym: BTreeMap<usize, u32> = BTreeMap::new();

    if is_dynamic {
        for &sym_id in plt_syms.iter().chain(got_syms.iter()) {
            if matches!(state.symbols[sym_id].kind, SymbolKind::Dynamic { .. })
                && !sym_to_dynsym.contains_key(&sym_id)
            {
                let idx = dynsym_entries.len() as u32;
                let name_off = push_cstr(&mut dynstr, &state.symbols[sym_id].name);
                dynsym_entries.push((name_off, 0x12, 0, 0)); // STB_GLOBAL | STT_FUNC, SHN_UNDEF
                sym_to_dynsym.insert(sym_id, idx);
            }
        }
    }

    let dynsym_export_start = dynsym_entries.len() as u32;
    let mut export_sym_ids = Vec::new();
    if config.output_kind == LinkOutputKind::SharedLibrary {
        for sym in &state.symbols {
            if sym.is_global
                && matches!(sym.kind, SymbolKind::Defined { .. })
                && !sym_to_dynsym.contains_key(&sym.id)
            {
                export_sym_ids.push(sym.id);
            }
        }
        export_sym_ids.sort_by_key(|&id| gnu_hash(&state.symbols[id].name));
        for &sym_id in &export_sym_ids {
            let idx = dynsym_entries.len() as u32;
            let name_off = push_cstr(&mut dynstr, &state.symbols[sym_id].name);
            dynsym_entries.push((name_off, 0x12, 1, 0)); // placeholder shndx=1, value patched later
            sym_to_dynsym.insert(sym_id, idx);
        }
    }

    let dynsym_bytes_len = dynsym_entries.len() * 24;
    let gnu_hash_bytes = build_gnu_hash(
        dynsym_export_start,
        &export_sym_ids
            .iter()
            .map(|&id| state.symbols[id].name.as_str())
            .collect::<Vec<_>>(),
    );

    let interp_bytes: Vec<u8> = if has_interp {
        if is_aarch64 {
            b"/lib/ld-linux-aarch64.so.1\0".to_vec()
        } else {
            b"/lib64/ld-linux-x86-64.so.2\0".to_vec()
        }
    } else {
        Vec::new()
    };

    // Layout text, rodata, data, bss
    let phnum: u16 = if has_interp {
        8 // PHDR, INTERP, LOAD(R), LOAD(RX), LOAD(RW), DYNAMIC, GNU_RELRO, GNU_STACK
    } else if is_dynamic {
        6 // LOAD(R), LOAD(RX), LOAD(RW), DYNAMIC, GNU_RELRO, GNU_STACK
    } else {
        4 // LOAD(R), LOAD(RX), LOAD(RW), GNU_STACK
    };

    let hdr_end = 64 + usize::from(phnum) * 56;
    let mut pos = align_up(hdr_end, 16);

    // R segment (headers + interp + dynsym + dynstr + gnu.hash + rela.dyn + rela.plt + rodata)
    let interp_off = pos;
    pos += interp_bytes.len();

    let dynsym_off = align_up(pos, 8);
    pos = dynsym_off + if is_dynamic { dynsym_bytes_len } else { 0 };

    let dynstr_off = pos;
    pos = dynstr_off + if is_dynamic { dynstr.len() } else { 0 };

    let gnu_hash_off = align_up(pos, 8);
    pos = gnu_hash_off + if is_dynamic { gnu_hash_bytes.len() } else { 0 };

    let rela_dyn_count = if is_dynamic {
        got_syms
            .iter()
            .filter(|&&sid| matches!(state.symbols[sid].kind, SymbolKind::Dynamic { .. }))
            .count()
    } else {
        0
    };
    let rela_plt_count = if is_dynamic { plt_syms.len() } else { 0 };

    let rela_dyn_off = align_up(pos, 8);
    pos = rela_dyn_off + rela_dyn_count * 24;

    let rela_plt_off = align_up(pos, 8);
    pos = rela_plt_off + rela_plt_count * 24;

    let rodata_off = align_up(pos, 16);
    let mut rodata_buf = Vec::new();
    let mut sec_rel_off: BTreeMap<usize, usize> = BTreeMap::new();
    for &sid in &rodata_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(rodata_buf.len(), sec.align as usize);
        rodata_buf.resize(aligned, 0);
        sec_rel_off.insert(sid, rodata_off + aligned);
        rodata_buf.extend_from_slice(&sec.data);
    }
    pos = rodata_off + rodata_buf.len();
    let r_seg_end = pos;

    // RX segment (.text + .plt)
    pos = align_up(pos, PAGE_ALIGN);
    let rx_seg_off = pos;
    let text_off = pos;
    let mut text_buf = Vec::new();
    for &sid in &text_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(text_buf.len(), sec.align as usize);
        text_buf.resize(aligned, 0);
        sec_rel_off.insert(sid, text_off + aligned);
        text_buf.extend_from_slice(&sec.data);
    }
    pos = text_off + text_buf.len();

    let plt_entry_size = 16usize;
    let plt_header_size = if plt_syms.is_empty() {
        0
    } else if is_aarch64 {
        32
    } else {
        16
    };
    let plt_off = align_up(pos, 16);
    let plt_size = plt_header_size + plt_syms.len() * plt_entry_size;
    pos = plt_off + plt_size;
    let rx_seg_end = pos;

    // RW segment (RELRO: .got, .dynamic; then .got.plt, .data, .bss)
    pos = align_up(pos, PAGE_ALIGN);
    let rw_seg_off = pos;

    let got_off = align_up(pos, 8);
    let got_size = got_syms.len() * 8;
    pos = got_off + got_size;

    let dyn_entries_count = if is_dynamic {
        needed_offs.len() + 12
    } else {
        0
    };
    let dynamic_off = align_up(pos, 8);
    let dynamic_size = dyn_entries_count * 16;
    pos = dynamic_off + dynamic_size;
    let relro_end = align_up(pos, 8);
    pos = relro_end;

    let got_plt_off = align_up(pos, 8);
    let got_plt_entries = if plt_syms.is_empty() {
        0
    } else {
        3 + plt_syms.len()
    };
    let got_plt_size = got_plt_entries * 8;
    pos = got_plt_off + got_plt_size;

    let data_off = align_up(pos, 16);
    let mut data_buf = Vec::new();
    for &sid in &data_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(data_buf.len(), sec.align as usize);
        data_buf.resize(aligned, 0);
        sec_rel_off.insert(sid, data_off + aligned);
        data_buf.extend_from_slice(&sec.data);
    }
    pos = data_off + data_buf.len();
    let rw_filesz = pos - rw_seg_off;

    let bss_off = align_up(pos, 16);
    let mut bss_size = 0usize;
    for &sid in &bss_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(bss_size, sec.align as usize);
        sec_rel_off.insert(sid, bss_off + aligned);
        bss_size = aligned + sec.data.len();
    }
    let rw_memsz = (bss_off + bss_size).saturating_sub(rw_seg_off).max(8);

    // Build section headers
    type ShdrTuple = (u32, u32, u64, u64, u64, u64, u32, u32, u64, u64);
    let mut shstrtab = vec![0u8];
    let mut shdrs: Vec<ShdrTuple> = Vec::new();
    shdrs.push((0, SHT_NULL, 0, 0, 0, 0, 0, 0, 0, 0));

    let sh_text_idx = shdrs.len() as u16;
    shdrs.push((
        push_cstr(&mut shstrtab, ".text"),
        SHT_PROGBITS,
        SHF_ALLOC | SHF_EXECINSTR,
        vm_base + text_off as u64,
        text_off as u64,
        text_buf.len() as u64,
        0,
        0,
        16,
        0,
    ));

    if !rodata_buf.is_empty() {
        shdrs.push((
            push_cstr(&mut shstrtab, ".rodata"),
            SHT_PROGBITS,
            SHF_ALLOC,
            vm_base + rodata_off as u64,
            rodata_off as u64,
            rodata_buf.len() as u64,
            0,
            0,
            16,
            0,
        ));
    }

    if !data_buf.is_empty() {
        shdrs.push((
            push_cstr(&mut shstrtab, ".data"),
            SHT_PROGBITS,
            SHF_ALLOC | SHF_WRITE,
            vm_base + data_off as u64,
            data_off as u64,
            data_buf.len() as u64,
            0,
            0,
            16,
            0,
        ));
    }

    if bss_size > 0 {
        shdrs.push((
            push_cstr(&mut shstrtab, ".bss"),
            SHT_NOBITS,
            SHF_ALLOC | SHF_WRITE,
            vm_base + bss_off as u64,
            bss_off as u64,
            bss_size as u64,
            0,
            0,
            16,
            0,
        ));
    }

    if is_dynamic {
        if has_interp {
            shdrs.push((
                push_cstr(&mut shstrtab, ".interp"),
                SHT_PROGBITS,
                SHF_ALLOC,
                vm_base + interp_off as u64,
                interp_off as u64,
                interp_bytes.len() as u64,
                0,
                0,
                1,
                0,
            ));
        }
        let dynstr_sh_idx = shdrs.len() as u32 + 1;
        let dynsym_sh_idx = shdrs.len() as u32;
        shdrs.push((
            push_cstr(&mut shstrtab, ".dynsym"),
            SHT_DYNSYM,
            SHF_ALLOC,
            vm_base + dynsym_off as u64,
            dynsym_off as u64,
            dynsym_bytes_len as u64,
            dynstr_sh_idx,
            1,
            8,
            24,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".dynstr"),
            SHT_STRTAB,
            SHF_ALLOC,
            vm_base + dynstr_off as u64,
            dynstr_off as u64,
            dynstr.len() as u64,
            0,
            0,
            1,
            0,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".gnu.hash"),
            SHT_GNU_HASH,
            SHF_ALLOC,
            vm_base + gnu_hash_off as u64,
            gnu_hash_off as u64,
            gnu_hash_bytes.len() as u64,
            dynsym_sh_idx,
            0,
            8,
            4,
        ));
        let got_plt_sh_idx = shdrs.len() as u32 + 4;
        shdrs.push((
            push_cstr(&mut shstrtab, ".rela.dyn"),
            SHT_RELA,
            SHF_ALLOC,
            vm_base + rela_dyn_off as u64,
            rela_dyn_off as u64,
            (rela_dyn_count * 24) as u64,
            dynsym_sh_idx,
            0,
            8,
            24,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".rela.plt"),
            SHT_RELA,
            SHF_ALLOC | SHF_INFO_LINK,
            vm_base + rela_plt_off as u64,
            rela_plt_off as u64,
            (rela_plt_count * 24) as u64,
            dynsym_sh_idx,
            got_plt_sh_idx,
            8,
            24,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".plt"),
            SHT_PROGBITS,
            SHF_ALLOC | SHF_EXECINSTR,
            vm_base + plt_off as u64,
            plt_off as u64,
            plt_size as u64,
            0,
            0,
            16,
            16,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".got"),
            SHT_PROGBITS,
            SHF_ALLOC | SHF_WRITE,
            vm_base + got_off as u64,
            got_off as u64,
            got_size as u64,
            0,
            0,
            8,
            8,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".got.plt"),
            SHT_PROGBITS,
            SHF_ALLOC | SHF_WRITE,
            vm_base + got_plt_off as u64,
            got_plt_off as u64,
            got_plt_size as u64,
            0,
            0,
            8,
            8,
        ));
        shdrs.push((
            push_cstr(&mut shstrtab, ".dynamic"),
            SHT_DYNAMIC,
            SHF_ALLOC | SHF_WRITE,
            vm_base + dynamic_off as u64,
            dynamic_off as u64,
            dynamic_size as u64,
            dynstr_sh_idx,
            0,
            8,
            16,
        ));
    }

    let shstrtab_off = align_up(pos, 8);
    let shstrndx = shdrs.len() as u16;
    let shstrtab_name = push_cstr(&mut shstrtab, ".shstrtab");
    shdrs.push((
        shstrtab_name,
        SHT_STRTAB,
        0,
        0,
        shstrtab_off as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    ));

    let shoff = align_up(shstrtab_off + shstrtab.len(), 8);
    let total_size = shoff + shdrs.len() * 64;
    let mut out = vec![0u8; total_size];

    let sym_vm = |sym_id: usize| -> u64 {
        match &state.symbols[sym_id].kind {
            SymbolKind::Defined { section_id, offset } => {
                let base = sec_rel_off.get(section_id).copied().unwrap_or(text_off);
                vm_base + base as u64 + *offset
            }
            SymbolKind::Absolute(v) => *v,
            _ => 0,
        }
    };

    let entry_vm = state
        .entry_symbol_id
        .map(sym_vm)
        .unwrap_or(vm_base + text_off as u64);

    // Write ELF header
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2;
    out[5] = 1;
    out[6] = 1;
    out[16..18].copy_from_slice(&e_type.to_le_bytes());
    out[18..20].copy_from_slice(&e_machine.to_le_bytes());
    out[20..24].copy_from_slice(&1u32.to_le_bytes());
    out[24..32].copy_from_slice(&entry_vm.to_le_bytes());
    out[32..40].copy_from_slice(&64u64.to_le_bytes());
    out[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
    out[52..54].copy_from_slice(&64u16.to_le_bytes());
    out[54..56].copy_from_slice(&56u16.to_le_bytes());
    out[56..58].copy_from_slice(&phnum.to_le_bytes());
    out[58..60].copy_from_slice(&64u16.to_le_bytes());
    out[60..62].copy_from_slice(&(shdrs.len() as u16).to_le_bytes());
    out[62..64].copy_from_slice(&shstrndx.to_le_bytes());

    // Write program headers
    let mut ph_idx = 0usize;
    let mut write_phdr = |p_type: u32,
                          p_flags: u32,
                          off: usize,
                          vaddr: u64,
                          filesz: usize,
                          memsz: usize,
                          align: u64| {
        let o = 64 + ph_idx * 56;
        out[o..o + 4].copy_from_slice(&p_type.to_le_bytes());
        out[o + 4..o + 8].copy_from_slice(&p_flags.to_le_bytes());
        out[o + 8..o + 16].copy_from_slice(&(off as u64).to_le_bytes());
        out[o + 16..o + 24].copy_from_slice(&vaddr.to_le_bytes());
        out[o + 24..o + 32].copy_from_slice(&vaddr.to_le_bytes());
        out[o + 32..o + 40].copy_from_slice(&(filesz as u64).to_le_bytes());
        out[o + 40..o + 48].copy_from_slice(&(memsz as u64).to_le_bytes());
        out[o + 48..o + 56].copy_from_slice(&align.to_le_bytes());
        ph_idx += 1;
    };

    if has_interp {
        write_phdr(
            PT_PHDR,
            PF_R,
            64,
            vm_base + 64,
            usize::from(phnum) * 56,
            usize::from(phnum) * 56,
            8,
        );
        write_phdr(
            PT_INTERP,
            PF_R,
            interp_off,
            vm_base + interp_off as u64,
            interp_bytes.len(),
            interp_bytes.len(),
            1,
        );
    }
    write_phdr(
        PT_LOAD,
        PF_R,
        0,
        vm_base,
        r_seg_end,
        r_seg_end,
        PAGE_ALIGN as u64,
    );
    write_phdr(
        PT_LOAD,
        PF_R | PF_X,
        rx_seg_off,
        vm_base + rx_seg_off as u64,
        rx_seg_end - rx_seg_off,
        rx_seg_end - rx_seg_off,
        PAGE_ALIGN as u64,
    );
    write_phdr(
        PT_LOAD,
        PF_R | PF_W,
        rw_seg_off,
        vm_base + rw_seg_off as u64,
        rw_filesz,
        rw_memsz,
        PAGE_ALIGN as u64,
    );
    if is_dynamic {
        write_phdr(
            PT_DYNAMIC,
            PF_R | PF_W,
            dynamic_off,
            vm_base + dynamic_off as u64,
            dynamic_size,
            dynamic_size,
            8,
        );
        write_phdr(
            PT_GNU_RELRO,
            PF_R,
            rw_seg_off,
            vm_base + rw_seg_off as u64,
            relro_end - rw_seg_off,
            relro_end - rw_seg_off,
            1,
        );
    }
    write_phdr(PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0, 16);

    // Copy section payloads
    if has_interp {
        out[interp_off..interp_off + interp_bytes.len()].copy_from_slice(&interp_bytes);
    }
    if !rodata_buf.is_empty() {
        out[rodata_off..rodata_off + rodata_buf.len()].copy_from_slice(&rodata_buf);
    }
    if !text_buf.is_empty() {
        out[text_off..text_off + text_buf.len()].copy_from_slice(&text_buf);
    }
    if !data_buf.is_empty() {
        out[data_off..data_off + data_buf.len()].copy_from_slice(&data_buf);
    }

    // Write PLT stubs and .got.plt
    if !plt_syms.is_empty() {
        let got_plt_vm = vm_base + got_plt_off as u64;
        let plt_vm = vm_base + plt_off as u64;
        for (idx, _) in plt_syms.iter().enumerate() {
            let entry_off = plt_off + plt_header_size + idx * plt_entry_size;
            let entry_vm = plt_vm + (plt_header_size + idx * plt_entry_size) as u64;
            let slot_vm = got_plt_vm + ((3 + idx) * 8) as u64;
            if is_aarch64 {
                // ADRP x16, slot_page; LDR x17, [x16, #slot_lo12]; ADD x16, x16, #slot_lo12; BR x17
                let page_diff =
                    (((slot_vm & !0xFFF) as i64 - (entry_vm & !0xFFF) as i64) >> 12) as u32;
                let adrp = 0x9000_0010u32
                    | ((page_diff & 0x3) << 29)
                    | (((page_diff >> 2) & 0x7_FFFF) << 5);
                let lo12 = (slot_vm & 0xFFF) as u32;
                let ldr = 0xF940_0211u32 | ((lo12 >> 3) << 10);
                let add = 0x9100_0210u32 | (lo12 << 10);
                let br = 0xD61F_0220u32;
                out[entry_off..entry_off + 4].copy_from_slice(&adrp.to_le_bytes());
                out[entry_off + 4..entry_off + 8].copy_from_slice(&ldr.to_le_bytes());
                out[entry_off + 8..entry_off + 12].copy_from_slice(&add.to_le_bytes());
                out[entry_off + 12..entry_off + 16].copy_from_slice(&br.to_le_bytes());
            } else {
                // jmp *slot(%rip)
                let disp = (slot_vm as i64 - (entry_vm as i64 + 6)) as i32;
                out[entry_off..entry_off + 2].copy_from_slice(&[0xFF, 0x25]);
                out[entry_off + 2..entry_off + 6].copy_from_slice(&disp.to_le_bytes());
            }
            // Pre-populate .got.plt[3+idx] with PLT0 address
            let gp_off = got_plt_off + (3 + idx) * 8;
            out[gp_off..gp_off + 8].copy_from_slice(&plt_vm.to_le_bytes());
        }
    }

    // Populate static GOT entries
    for (idx, &sym_id) in got_syms.iter().enumerate() {
        let g_off = got_off + idx * 8;
        let val = sym_vm(sym_id);
        out[g_off..g_off + 8].copy_from_slice(&val.to_le_bytes());
    }

    // Apply relocations to output buffer
    for &sid in text_secs
        .iter()
        .chain(rodata_secs.iter())
        .chain(data_secs.iter())
    {
        let sec = &state.sections[sid];
        let sec_file_off = sec_rel_off[&sid];
        for r in &sec.relocs {
            let patch_off = sec_file_off + r.offset as usize;
            let pc_vm = vm_base + patch_off as u64;
            let target_vm = if let Some(&plt_idx) = plt_sym_set.get(&r.symbol_id) {
                vm_base + (plt_off + plt_header_size + plt_idx * plt_entry_size) as u64
            } else {
                sym_vm(r.symbol_id)
            };
            let got_slot_vm = got_sym_set
                .get(&r.symbol_id)
                .map(|&idx| vm_base + (got_off + idx * 8) as u64)
                .unwrap_or(target_vm);

            apply_elf_reloc(
                &mut out,
                patch_off,
                pc_vm,
                target_vm,
                got_slot_vm,
                r.kind,
                r.addend,
            )?;
        }
    }

    // Write dynamic tables
    if is_dynamic {
        for (i, &sym_id) in export_sym_ids.iter().enumerate() {
            let idx = dynsym_export_start as usize + i;
            dynsym_entries[idx].2 = sh_text_idx;
            dynsym_entries[idx].3 = sym_vm(sym_id);
        }
        for (i, (st_name, st_info, st_shndx, st_value)) in dynsym_entries.iter().enumerate() {
            let o = dynsym_off + i * 24;
            out[o..o + 4].copy_from_slice(&st_name.to_le_bytes());
            out[o + 4] = *st_info;
            out[o + 6..o + 8].copy_from_slice(&st_shndx.to_le_bytes());
            out[o + 8..o + 16].copy_from_slice(&st_value.to_le_bytes());
        }
        out[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);
        out[gnu_hash_off..gnu_hash_off + gnu_hash_bytes.len()].copy_from_slice(&gnu_hash_bytes);

        let glob_dat_type: u64 = if is_aarch64 { 1025 } else { 6 };
        let jump_slot_type: u64 = if is_aarch64 { 1026 } else { 7 };

        let mut rd_idx = 0usize;
        for (got_idx, &sym_id) in got_syms.iter().enumerate() {
            if let Some(&dynsym_idx) = sym_to_dynsym.get(&sym_id) {
                let o = rela_dyn_off + rd_idx * 24;
                let r_offset = vm_base + (got_off + got_idx * 8) as u64;
                let r_info = (u64::from(dynsym_idx) << 32) | glob_dat_type;
                out[o..o + 8].copy_from_slice(&r_offset.to_le_bytes());
                out[o + 8..o + 16].copy_from_slice(&r_info.to_le_bytes());
                rd_idx += 1;
            }
        }
        for (plt_idx, &sym_id) in plt_syms.iter().enumerate() {
            if let Some(&dynsym_idx) = sym_to_dynsym.get(&sym_id) {
                let o = rela_plt_off + plt_idx * 24;
                let r_offset = vm_base + (got_plt_off + (3 + plt_idx) * 8) as u64;
                let r_info = (u64::from(dynsym_idx) << 32) | jump_slot_type;
                out[o..o + 8].copy_from_slice(&r_offset.to_le_bytes());
                out[o + 8..o + 16].copy_from_slice(&r_info.to_le_bytes());
            }
        }

        let mut dyn_kv: Vec<(i64, u64)> = Vec::new();
        for noff in needed_offs {
            dyn_kv.push((1, u64::from(noff))); // DT_NEEDED
        }
        dyn_kv.push((0x6FFF_FEF5u32 as i64, vm_base + gnu_hash_off as u64)); // DT_GNU_HASH
        dyn_kv.push((5, vm_base + dynstr_off as u64)); // DT_STRTAB
        dyn_kv.push((6, vm_base + dynsym_off as u64)); // DT_SYMTAB
        dyn_kv.push((10, dynstr.len() as u64)); // DT_STRSZ
        dyn_kv.push((11, 24)); // DT_SYMENT
        if !plt_syms.is_empty() {
            dyn_kv.push((3, vm_base + got_plt_off as u64)); // DT_PLTGOT
            dyn_kv.push((2, (rela_plt_count * 24) as u64)); // DT_PLTRELSZ
            dyn_kv.push((20, 7)); // DT_PLTREL = DT_RELA
            dyn_kv.push((23, vm_base + rela_plt_off as u64)); // DT_JMPREL
        }
        if rela_dyn_count > 0 {
            dyn_kv.push((7, vm_base + rela_dyn_off as u64)); // DT_RELA
            dyn_kv.push((8, (rela_dyn_count * 24) as u64)); // DT_RELASZ
            dyn_kv.push((9, 24)); // DT_RELAENT
        }
        dyn_kv.push((0, 0)); // DT_NULL

        for (i, (tag, val)) in dyn_kv.iter().enumerate() {
            let o = dynamic_off + i * 16;
            out[o..o + 8].copy_from_slice(&tag.to_le_bytes());
            out[o + 8..o + 16].copy_from_slice(&val.to_le_bytes());
        }
    }

    // Write .shstrtab and section headers
    out[shstrtab_off..shstrtab_off + shstrtab.len()].copy_from_slice(&shstrtab);
    for (i, s) in shdrs.iter().enumerate() {
        let o = shoff + i * 64;
        out[o..o + 4].copy_from_slice(&s.0.to_le_bytes());
        out[o + 4..o + 8].copy_from_slice(&s.1.to_le_bytes());
        out[o + 8..o + 16].copy_from_slice(&s.2.to_le_bytes());
        out[o + 16..o + 24].copy_from_slice(&s.3.to_le_bytes());
        out[o + 24..o + 32].copy_from_slice(&s.4.to_le_bytes());
        out[o + 32..o + 40].copy_from_slice(&s.5.to_le_bytes());
        out[o + 40..o + 44].copy_from_slice(&s.6.to_le_bytes());
        out[o + 44..o + 48].copy_from_slice(&s.7.to_le_bytes());
        out[o + 48..o + 56].copy_from_slice(&s.8.to_le_bytes());
        out[o + 56..o + 64].copy_from_slice(&s.9.to_le_bytes());
    }

    Ok(out)
}

fn build_gnu_hash(symoffset: u32, exported: &[&str]) -> Vec<u8> {
    let nbuckets: u32 = if exported.is_empty() {
        1
    } else {
        exported.len().min(64) as u32
    };
    let bloom_size: u32 = 1;
    let bloom_shift: u32 = 6;
    let mut out = Vec::new();
    out.extend_from_slice(&nbuckets.to_le_bytes());
    out.extend_from_slice(&symoffset.to_le_bytes());
    out.extend_from_slice(&bloom_size.to_le_bytes());
    out.extend_from_slice(&bloom_shift.to_le_bytes());

    let mut bloom: u64 = 0;
    let hashes: Vec<u32> = exported.iter().map(|s| gnu_hash(s)).collect();
    for &h in &hashes {
        bloom |= 1u64 << (h % 64);
        bloom |= 1u64 << ((h >> bloom_shift) % 64);
    }
    out.extend_from_slice(&bloom.to_le_bytes());

    let mut buckets = vec![0u32; nbuckets as usize];
    for (i, &h) in hashes.iter().enumerate() {
        let b = (h % nbuckets) as usize;
        if buckets[b] == 0 {
            buckets[b] = symoffset + i as u32;
        }
    }
    for b in buckets {
        out.extend_from_slice(&b.to_le_bytes());
    }
    for (i, &h) in hashes.iter().enumerate() {
        let mut val = h & !1;
        if i + 1 == hashes.len() || (hashes[i + 1] % nbuckets) != (h % nbuckets) {
            val |= 1;
        }
        out.extend_from_slice(&val.to_le_bytes());
    }
    out
}

fn apply_elf_reloc(
    out: &mut [u8],
    off: usize,
    pc_vm: u64,
    target_vm: u64,
    got_slot_vm: u64,
    kind: LinkRelocKind,
    addend: i64,
) -> Result<(), LinkError> {
    let val = (target_vm as i64).wrapping_add(addend);
    match kind {
        LinkRelocKind::Aarch64Call26 | LinkRelocKind::Aarch64Jump26 => {
            let diff = (val - pc_vm as i64) >> 2;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFC00_0000) | ((diff as u32) & 0x03FF_FFFF);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64AdrPrelPgHi21 => {
            let page_diff = ((val & !0xFFF) - (pc_vm as i64 & !0xFFF)) >> 12;
            let imm = page_diff as u32;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0x9F00_001F) | ((imm & 0x3) << 29) | (((imm >> 2) & 0x7_FFFF) << 5);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64AddAbsLo12Nc => {
            let lo12 = (val as u32) & 0xFFF;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFFC0_03FF) | (lo12 << 10);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64Ldst64AbsLo12Nc => {
            let lo12 = (val as u32) & 0xFFF;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFFC0_03FF) | ((lo12 >> 3) << 10);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64AdrGotPage => {
            let page_diff = ((got_slot_vm as i64 & !0xFFF) - (pc_vm as i64 & !0xFFF)) >> 12;
            let imm = page_diff as u32;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0x9F00_001F) | ((imm & 0x3) << 29) | (((imm >> 2) & 0x7_FFFF) << 5);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64Ld64GotLo12Nc => {
            let lo12 = (got_slot_vm as u32) & 0xFFF;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFFC0_03FF) | ((lo12 >> 3) << 10);
            out[off..off + 4].copy_from_slice(&insn.to_le_bytes());
        }
        LinkRelocKind::Aarch64Abs64 | LinkRelocKind::X86Abs64 => {
            out[off..off + 8].copy_from_slice(&(val as u64).to_le_bytes());
        }
        LinkRelocKind::X86Plt32 | LinkRelocKind::X86Pc32 => {
            let disp = (val - pc_vm as i64) as i32;
            out[off..off + 4].copy_from_slice(&disp.to_le_bytes());
        }
        LinkRelocKind::X86Gotpcrel | LinkRelocKind::X86RexGotpcrelx => {
            let disp = (got_slot_vm as i64 + addend - pc_vm as i64) as i32;
            out[off..off + 4].copy_from_slice(&disp.to_le_bytes());
        }
        other => {
            return Err(LinkError::new(format!(
                "unexpected relocation {other:?} in ELF linker"
            )));
        }
    }
    Ok(())
}
