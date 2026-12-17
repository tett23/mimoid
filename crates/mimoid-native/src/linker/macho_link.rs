use std::collections::BTreeMap;

use super::super::macho::{build_adhoc_codesig, build_exports_trie};
use super::symtab::{LinkState, SymbolKind};
use super::{LinkConfig, LinkError, LinkOutputKind, LinkRelocKind};

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const CPU_TYPE_ARM64: u32 = 0x0100_000C;
const CPU_SUBTYPE_ARM64_ALL: u32 = 0;
const MH_EXECUTE: u32 = 2;
const MH_DYLIB: u32 = 6;
const MH_NOUNDEFS: u32 = 0x1;
const MH_DYLDLINK: u32 = 0x4;
const MH_TWOLEVEL: u32 = 0x80;
const MH_PIE: u32 = 0x0020_0000;

const LC_SYMTAB: u32 = 0x02;
const LC_DYSYMTAB: u32 = 0x0B;
const LC_LOAD_DYLIB: u32 = 0x0C;
const LC_ID_DYLIB: u32 = 0x0D;
const LC_LOAD_DYLINKER: u32 = 0x0E;
const LC_SEGMENT_64: u32 = 0x19;
const LC_UUID: u32 = 0x1B;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_MAIN: u32 = 0x8000_0028;
const LC_DYLD_EXPORTS_TRIE: u32 = 0x8000_0033;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;

const PAGE_SIZE: usize = 0x4000;
const TEXT_VM_BASE: u64 = 0x1_0000_0000;

fn align_up(v: usize, a: usize) -> usize {
    let a = a.max(1);
    (v + a - 1) & !(a - 1)
}

fn write_u16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

fn write_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

fn write_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

fn write_fixed16(b: &mut [u8], o: usize, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(16);
    b[o..o + len].copy_from_slice(&bytes[..len]);
}

pub fn emit_macho(state: &LinkState, config: &LinkConfig) -> Result<Vec<u8>, LinkError> {
    let as_dylib = config.output_kind == LinkOutputKind::SharedLibrary;
    let vm_base: u64 = if as_dylib { 0 } else { TEXT_VM_BASE };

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
        } else if sec.is_write && sec.name == "__bss" {
            bss_secs.push(sec.id);
        } else {
            data_secs.push(sec.id);
        }
    }

    // Collect GOT and Stub symbols
    let mut got_syms: Vec<usize> = Vec::new();
    let mut got_sym_set: BTreeMap<usize, usize> = BTreeMap::new();
    let mut stub_syms: Vec<usize> = Vec::new();
    let mut stub_sym_set: BTreeMap<usize, usize> = BTreeMap::new();

    for &sid in text_secs
        .iter()
        .chain(rodata_secs.iter())
        .chain(data_secs.iter())
    {
        for r in &state.sections[sid].relocs {
            let sym = &state.symbols[r.symbol_id];
            let is_dyn = matches!(sym.kind, SymbolKind::Dynamic { .. });
            if r.kind.needs_got() {
                if let std::collections::btree_map::Entry::Vacant(e) =
                    got_sym_set.entry(r.symbol_id)
                {
                    let idx = got_syms.len();
                    e.insert(idx);
                    got_syms.push(r.symbol_id);
                }
            } else if is_dyn
                && r.kind == LinkRelocKind::MachoArm64Branch26
                && let std::collections::btree_map::Entry::Vacant(e) =
                    stub_sym_set.entry(r.symbol_id)
            {
                let idx = stub_syms.len();
                e.insert(idx);
                stub_syms.push(r.symbol_id);
                if let std::collections::btree_map::Entry::Vacant(ge) =
                    got_sym_set.entry(r.symbol_id)
                {
                    let gidx = got_syms.len();
                    ge.insert(gidx);
                    got_syms.push(r.symbol_id);
                }
            }
        }
    }

    // Ensure at least libSystem.B.dylib is loaded for dyld compatibility on Darwin.
    let mut dylibs = state.shared_libs.clone();
    if dylibs.is_empty() {
        dylibs.push("/usr/lib/libSystem.B.dylib".to_owned());
    }

    let load_dylib_cmd_sizes: Vec<usize> = dylibs
        .iter()
        .map(|p| align_up(24 + p.len() + 1, 8))
        .collect();
    let total_load_dylib_size: usize = load_dylib_cmd_sizes.iter().sum();

    let n_text_sects: u32 =
        1 + u32::from(!stub_syms.is_empty()) + u32::from(!rodata_secs.is_empty());
    let has_data_const = !got_syms.is_empty();
    let has_data_seg = !data_secs.is_empty() || !bss_secs.is_empty();
    let n_data_sects: u32 = u32::from(!data_secs.is_empty()) + u32::from(!bss_secs.is_empty());

    let mut seg_count = 0usize;
    if !as_dylib {
        seg_count += 1; // __PAGEZERO
    }
    seg_count += 1; // __TEXT
    let data_const_seg_idx = seg_count;
    if has_data_const {
        seg_count += 1; // __DATA_CONST
    }
    if has_data_seg {
        seg_count += 1; // __DATA
    }
    seg_count += 1; // __LINKEDIT

    let mut ncmds: u32 = if as_dylib { 1 } else { 2 }; // __TEXT + (__PAGEZERO)
    let mut sizeofcmds: u32 = if as_dylib { 0 } else { 72 } + (72 + 80 * n_text_sects);
    if has_data_const {
        ncmds += 1;
        sizeofcmds += 72 + 80;
    }
    if has_data_seg {
        ncmds += 1;
        sizeofcmds += 72 + 80 * n_data_sects;
    }
    ncmds += 1; // __LINKEDIT
    sizeofcmds += 72;

    if as_dylib {
        ncmds += 1; // LC_ID_DYLIB
        sizeofcmds += 48;
    } else {
        ncmds += 2; // LC_LOAD_DYLINKER + LC_MAIN
        sizeofcmds += 32 + 24;
    }
    // LC_DYLD_CHAINED_FIXUPS, LC_DYLD_EXPORTS_TRIE, LC_SYMTAB, LC_DYSYMTAB, LC_UUID, LC_BUILD_VERSION, LC_CODE_SIGNATURE
    ncmds += 7 + dylibs.len() as u32;
    sizeofcmds += 16 + 16 + 24 + 80 + 24 + 24 + 16 + total_load_dylib_size as u32;

    let hdr_end = 32 + sizeofcmds as usize;
    let text_off = align_up(hdr_end, 16);

    let mut sec_file_off: BTreeMap<usize, usize> = BTreeMap::new();
    let mut text_buf = Vec::new();
    for &sid in &text_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(text_buf.len(), sec.align as usize);
        text_buf.resize(aligned, 0);
        sec_file_off.insert(sid, text_off + aligned);
        text_buf.extend_from_slice(&sec.data);
    }
    if text_buf.is_empty() {
        text_buf.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // RET fallback
    }

    let stubs_off = align_up(text_off + text_buf.len(), 4);
    let stubs_len = stub_syms.len() * 12;

    let rodata_off = align_up(stubs_off + stubs_len, 8);
    let mut rodata_buf = Vec::new();
    for &sid in &rodata_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(rodata_buf.len(), sec.align as usize);
        rodata_buf.resize(aligned, 0);
        sec_file_off.insert(sid, rodata_off + aligned);
        rodata_buf.extend_from_slice(&sec.data);
    }

    let text_seg_end = rodata_off + rodata_buf.len();
    let text_seg_size = align_up(text_seg_end, PAGE_SIZE);
    let mut pos = text_seg_size;

    // __DATA_CONST
    let data_const_off = pos;
    let got_len = got_syms.len() * 8;
    let data_const_seg_size = if has_data_const {
        let s = align_up(got_len.max(8), PAGE_SIZE);
        pos += s;
        s
    } else {
        0
    };

    // __DATA
    let data_seg_off = pos;
    let mut data_buf = Vec::new();
    for &sid in &data_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(data_buf.len(), sec.align as usize);
        data_buf.resize(aligned, 0);
        sec_file_off.insert(sid, data_seg_off + aligned);
        data_buf.extend_from_slice(&sec.data);
    }
    let bss_off = data_seg_off + align_up(data_buf.len(), 8);
    let mut bss_size = 0usize;
    for &sid in &bss_secs {
        let sec = &state.sections[sid];
        let aligned = align_up(bss_size, sec.align as usize);
        sec_file_off.insert(sid, bss_off + aligned);
        bss_size = aligned + sec.data.len();
    }
    let data_seg_filesz = if has_data_seg {
        align_up(data_buf.len(), PAGE_SIZE)
    } else {
        0
    };
    let data_seg_vmsz = if has_data_seg {
        align_up(data_buf.len() + bss_size, PAGE_SIZE)
    } else {
        0
    };
    if has_data_seg {
        pos += data_seg_filesz;
    }

    let linkedit_off = pos;

    let sym_img_off = |sym_id: usize| -> u64 {
        match &state.symbols[sym_id].kind {
            SymbolKind::Defined { section_id, offset } => {
                let foff = sec_file_off.get(section_id).copied().unwrap_or(text_off);
                foff as u64 + *offset
            }
            SymbolKind::Absolute(v) => *v,
            _ => 0,
        }
    };

    // Build chained fixups
    let mut chained_imports: Vec<(String, u32)> = Vec::new();
    let mut sym_to_import_ord: BTreeMap<usize, usize> = BTreeMap::new();
    for &sym_id in &got_syms {
        if let SymbolKind::Dynamic { lib_index } = state.symbols[sym_id].kind {
            let ord = chained_imports.len();
            chained_imports.push((state.symbols[sym_id].name.clone(), (lib_index + 1) as u32));
            sym_to_import_ord.insert(sym_id, ord);
        }
    }

    let fixups = build_chained_fixups(
        data_const_off as u64,
        &chained_imports,
        seg_count,
        data_const_seg_idx,
        has_data_const,
    );

    // Build exports trie
    let mut export_syms: Vec<(String, u64)> = Vec::new();
    if as_dylib {
        for sym in &state.symbols {
            if sym.is_global && matches!(sym.kind, SymbolKind::Defined { .. }) {
                export_syms.push((sym.name.clone(), sym_img_off(sym.id)));
            }
        }
    } else if let Some(entry_id) = state.entry_symbol_id {
        export_syms.push((config.entry_symbol.clone(), sym_img_off(entry_id)));
    }
    let export_refs: Vec<(&str, u64)> = export_syms.iter().map(|(n, o)| (n.as_str(), *o)).collect();
    let exports_trie = build_exports_trie(&export_refs);

    // Build minimal symtab + strtab + indirect symtab
    let mut strtab = vec![0u8];
    let mut sym_entries: Vec<(u32, u8, u8, u16, u64)> = Vec::new();
    for (name, img_off) in &export_syms {
        let noff = strtab.len() as u32;
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
        sym_entries.push((
            noff,
            0x0F,
            1,
            if as_dylib { 0 } else { 0x0010 },
            vm_base + *img_off,
        ));
    }
    let n_extdef = sym_entries.len() as u32;
    let mut imp_sym_indices: BTreeMap<usize, u32> = BTreeMap::new();
    for &sym_id in &got_syms {
        if matches!(state.symbols[sym_id].kind, SymbolKind::Dynamic { .. }) {
            let sidx = sym_entries.len() as u32;
            let noff = strtab.len() as u32;
            strtab.extend_from_slice(state.symbols[sym_id].name.as_bytes());
            strtab.push(0);
            sym_entries.push((noff, 0x01, 0, 0x0100, 0));
            imp_sym_indices.insert(sym_id, sidx);
        }
    }
    let n_undef = sym_entries.len() as u32 - n_extdef;
    while !strtab.len().is_multiple_of(8) {
        strtab.push(0);
    }

    let indirect_count = stub_syms.len() + got_syms.len();

    let fixups_off = linkedit_off;
    let exports_off = fixups_off + fixups.len();
    let symoff = exports_off + exports_trie.len();
    let stroff = symoff + sym_entries.len() * 16;
    let indirectsymoff = stroff + strtab.len();
    let codesig_off = align_up(indirectsymoff + indirect_count * 4, 16);

    let ident = b"mimoid.out\0";
    let n_code_slots = codesig_off.div_ceil(4096);
    let codesig_size = 12 + 8 + 88 + ident.len() + n_code_slots * 32;
    let linkedit_filesize = codesig_off + codesig_size - linkedit_off;
    let linkedit_vmsize = align_up(linkedit_filesize, PAGE_SIZE);
    let total_size = codesig_off + codesig_size;

    let mut out = vec![0u8; total_size];

    // Write mach_header_64
    let filetype = if as_dylib { MH_DYLIB } else { MH_EXECUTE };
    let mh_flags = MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | if as_dylib { 0 } else { MH_PIE };
    write_u32(&mut out, 0, MH_MAGIC_64);
    write_u32(&mut out, 4, CPU_TYPE_ARM64);
    write_u32(&mut out, 8, CPU_SUBTYPE_ARM64_ALL);
    write_u32(&mut out, 12, filetype);
    write_u32(&mut out, 16, ncmds);
    write_u32(&mut out, 20, sizeofcmds);
    write_u32(&mut out, 24, mh_flags);

    let mut lc = 32usize;
    if !as_dylib {
        write_u32(&mut out, lc, LC_SEGMENT_64);
        write_u32(&mut out, lc + 4, 72);
        write_fixed16(&mut out, lc + 8, "__PAGEZERO");
        write_u64(&mut out, lc + 32, TEXT_VM_BASE);
        lc += 72;
    }

    // __TEXT
    let text_cmd_size = 72 + 80 * n_text_sects;
    write_u32(&mut out, lc, LC_SEGMENT_64);
    write_u32(&mut out, lc + 4, text_cmd_size);
    write_fixed16(&mut out, lc + 8, "__TEXT");
    write_u64(&mut out, lc + 24, vm_base);
    write_u64(&mut out, lc + 32, text_seg_size as u64);
    write_u64(&mut out, lc + 40, 0);
    write_u64(&mut out, lc + 48, text_seg_size as u64);
    write_u32(&mut out, lc + 56, 5);
    write_u32(&mut out, lc + 60, 5);
    write_u32(&mut out, lc + 64, n_text_sects);
    let mut sc = lc + 72;
    write_section64(
        &mut out[sc..sc + 80],
        "__text",
        "__TEXT",
        vm_base + text_off as u64,
        text_buf.len() as u64,
        text_off as u32,
        2,
        0x8000_0400,
        0,
        0,
    );
    sc += 80;
    if !stub_syms.is_empty() {
        write_section64(
            &mut out[sc..sc + 80],
            "__stubs",
            "__TEXT",
            vm_base + stubs_off as u64,
            stubs_len as u64,
            stubs_off as u32,
            2,
            0x8000_0408,
            0,
            12,
        );
        sc += 80;
    }
    if !rodata_secs.is_empty() {
        write_section64(
            &mut out[sc..sc + 80],
            "__const",
            "__TEXT",
            vm_base + rodata_off as u64,
            rodata_buf.len() as u64,
            rodata_off as u32,
            3,
            0,
            0,
            0,
        );
    }
    lc += text_cmd_size as usize;

    // __DATA_CONST
    if has_data_const {
        write_u32(&mut out, lc, LC_SEGMENT_64);
        write_u32(&mut out, lc + 4, 72 + 80);
        write_fixed16(&mut out, lc + 8, "__DATA_CONST");
        write_u64(&mut out, lc + 24, vm_base + data_const_off as u64);
        write_u64(&mut out, lc + 32, data_const_seg_size as u64);
        write_u64(&mut out, lc + 40, data_const_off as u64);
        write_u64(&mut out, lc + 48, data_const_seg_size as u64);
        write_u32(&mut out, lc + 56, 3);
        write_u32(&mut out, lc + 60, 3);
        write_u32(&mut out, lc + 64, 1);
        write_section64(
            &mut out[lc + 72..lc + 152],
            "__got",
            "__DATA_CONST",
            vm_base + data_const_off as u64,
            got_len as u64,
            data_const_off as u32,
            3,
            0x06,
            stub_syms.len() as u32,
            0,
        );
        lc += 152;
    }

    // __DATA
    if has_data_seg {
        let data_cmd_size = 72 + 80 * n_data_sects;
        write_u32(&mut out, lc, LC_SEGMENT_64);
        write_u32(&mut out, lc + 4, data_cmd_size);
        write_fixed16(&mut out, lc + 8, "__DATA");
        write_u64(&mut out, lc + 24, vm_base + data_seg_off as u64);
        write_u64(&mut out, lc + 32, data_seg_vmsz as u64);
        write_u64(&mut out, lc + 40, data_seg_off as u64);
        write_u64(&mut out, lc + 48, data_seg_filesz as u64);
        write_u32(&mut out, lc + 56, 3);
        write_u32(&mut out, lc + 60, 3);
        write_u32(&mut out, lc + 64, n_data_sects);
        let mut dsc = lc + 72;
        if !data_secs.is_empty() {
            write_section64(
                &mut out[dsc..dsc + 80],
                "__data",
                "__DATA",
                vm_base + data_seg_off as u64,
                data_buf.len() as u64,
                data_seg_off as u32,
                3,
                0,
                0,
                0,
            );
            dsc += 80;
        }
        if !bss_secs.is_empty() {
            write_section64(
                &mut out[dsc..dsc + 80],
                "__bss",
                "__DATA",
                vm_base + bss_off as u64,
                bss_size as u64,
                0,
                3,
                0x01,
                0,
                0,
            );
        }
        lc += data_cmd_size as usize;
    }

    // __LINKEDIT
    write_u32(&mut out, lc, LC_SEGMENT_64);
    write_u32(&mut out, lc + 4, 72);
    write_fixed16(&mut out, lc + 8, "__LINKEDIT");
    write_u64(&mut out, lc + 24, vm_base + linkedit_off as u64);
    write_u64(&mut out, lc + 32, linkedit_vmsize as u64);
    write_u64(&mut out, lc + 40, linkedit_off as u64);
    write_u64(&mut out, lc + 48, linkedit_filesize as u64);
    write_u32(&mut out, lc + 56, 1);
    write_u32(&mut out, lc + 60, 1);
    lc += 72;

    if as_dylib {
        write_u32(&mut out, lc, LC_ID_DYLIB);
        write_u32(&mut out, lc + 4, 48);
        write_u32(&mut out, lc + 8, 24);
        write_u32(&mut out, lc + 12, 2);
        write_u32(&mut out, lc + 16, 0x0001_0000);
        write_u32(&mut out, lc + 20, 0x0001_0000);
        out[lc + 24..lc + 39].copy_from_slice(b"libmimoid.dylib");
        lc += 48;
    } else {
        write_u32(&mut out, lc, LC_LOAD_DYLINKER);
        write_u32(&mut out, lc + 4, 32);
        write_u32(&mut out, lc + 8, 12);
        out[lc + 12..lc + 26].copy_from_slice(b"/usr/lib/dyld\0");
        lc += 32;
    }

    // LC_DYLD_CHAINED_FIXUPS
    write_u32(&mut out, lc, LC_DYLD_CHAINED_FIXUPS);
    write_u32(&mut out, lc + 4, 16);
    write_u32(&mut out, lc + 8, fixups_off as u32);
    write_u32(&mut out, lc + 12, fixups.len() as u32);
    lc += 16;

    // LC_DYLD_EXPORTS_TRIE
    write_u32(&mut out, lc, LC_DYLD_EXPORTS_TRIE);
    write_u32(&mut out, lc + 4, 16);
    write_u32(&mut out, lc + 8, exports_off as u32);
    write_u32(&mut out, lc + 12, exports_trie.len() as u32);
    lc += 16;

    // LC_SYMTAB
    write_u32(&mut out, lc, LC_SYMTAB);
    write_u32(&mut out, lc + 4, 24);
    write_u32(&mut out, lc + 8, symoff as u32);
    write_u32(&mut out, lc + 12, sym_entries.len() as u32);
    write_u32(&mut out, lc + 16, stroff as u32);
    write_u32(&mut out, lc + 20, strtab.len() as u32);
    lc += 24;

    // LC_DYSYMTAB
    write_u32(&mut out, lc, LC_DYSYMTAB);
    write_u32(&mut out, lc + 4, 80);
    write_u32(&mut out, lc + 16, 0);
    write_u32(&mut out, lc + 20, n_extdef);
    write_u32(&mut out, lc + 24, n_extdef);
    write_u32(&mut out, lc + 28, n_undef);
    write_u32(&mut out, lc + 56, indirectsymoff as u32);
    write_u32(&mut out, lc + 60, indirect_count as u32);
    lc += 80;

    // LC_UUID
    write_u32(&mut out, lc, LC_UUID);
    write_u32(&mut out, lc + 4, 24);
    out[lc + 8..lc + 24].copy_from_slice(&[
        0x4D, 0x49, 0x4D, 0x4F, 0x49, 0x44, 0x40, 0x96, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01,
    ]);
    lc += 24;

    // LC_BUILD_VERSION (macOS 15.0, SDK 15.0)
    write_u32(&mut out, lc, LC_BUILD_VERSION);
    write_u32(&mut out, lc + 4, 24);
    write_u32(&mut out, lc + 8, 1);
    write_u32(&mut out, lc + 12, 0x000F_0000);
    write_u32(&mut out, lc + 16, 0x000F_0000);
    lc += 24;

    if !as_dylib {
        let entryoff = state
            .entry_symbol_id
            .map(sym_img_off)
            .unwrap_or(text_off as u64);
        write_u32(&mut out, lc, LC_MAIN);
        write_u32(&mut out, lc + 4, 24);
        write_u64(&mut out, lc + 8, entryoff);
        lc += 24;
    }

    for (lib, cmd_sz) in dylibs.iter().zip(load_dylib_cmd_sizes.iter()) {
        write_u32(&mut out, lc, LC_LOAD_DYLIB);
        write_u32(&mut out, lc + 4, *cmd_sz as u32);
        write_u32(&mut out, lc + 8, 24);
        write_u32(&mut out, lc + 12, 2);
        write_u32(&mut out, lc + 16, 0x054F_0000);
        write_u32(&mut out, lc + 20, 0x0001_0000);
        out[lc + 24..lc + 24 + lib.len()].copy_from_slice(lib.as_bytes());
        lc += *cmd_sz;
    }

    // LC_CODE_SIGNATURE
    write_u32(&mut out, lc, LC_CODE_SIGNATURE);
    write_u32(&mut out, lc + 4, 16);
    write_u32(&mut out, lc + 8, codesig_off as u32);
    write_u32(&mut out, lc + 12, codesig_size as u32);

    // Copy section contents
    out[text_off..text_off + text_buf.len()].copy_from_slice(&text_buf);
    if !rodata_buf.is_empty() {
        out[rodata_off..rodata_off + rodata_buf.len()].copy_from_slice(&rodata_buf);
    }
    if !data_buf.is_empty() {
        out[data_seg_off..data_seg_off + data_buf.len()].copy_from_slice(&data_buf);
    }

    // Write __stubs (ADRP x16, got_page; LDR x16, [x16, #got_lo12]; BR x16)
    for (stub_idx, &sym_id) in stub_syms.iter().enumerate() {
        let got_idx = got_sym_set[&sym_id];
        let stub_off = stubs_off + stub_idx * 12;
        let stub_vm = vm_base + stub_off as u64;
        let got_vm = vm_base + (data_const_off + got_idx * 8) as u64;
        let page_diff = (((got_vm & !0xFFF) as i64 - (stub_vm & !0xFFF) as i64) >> 12) as u32;
        let adrp =
            0x9000_0010u32 | ((page_diff & 0x3) << 29) | (((page_diff >> 2) & 0x7_FFFF) << 5);
        let lo12_scaled = ((got_vm & 0xFFF) as u32) >> 3;
        let ldr = 0xF940_0210u32 | (lo12_scaled << 10);
        let br = 0xD61F_0200u32;
        write_u32(&mut out, stub_off, adrp);
        write_u32(&mut out, stub_off + 4, ldr);
        write_u32(&mut out, stub_off + 8, br);
    }

    // Populate __got with chained bind/rebase words
    for (idx, &sym_id) in got_syms.iter().enumerate() {
        let next = if idx + 1 < got_syms.len() { 2u64 } else { 0u64 };
        let val = if let Some(&ord) = sym_to_import_ord.get(&sym_id) {
            (1u64 << 63) | (next << 51) | (ord as u64)
        } else {
            let target_off = sym_img_off(sym_id);
            (next << 51) | (target_off & 0x000F_FFFF_FFFF)
        };
        write_u64(&mut out, data_const_off + idx * 8, val);
    }

    // Apply relocations
    for &sid in text_secs
        .iter()
        .chain(rodata_secs.iter())
        .chain(data_secs.iter())
    {
        let sec = &state.sections[sid];
        let base_off = sec_file_off[&sid];
        for r in &sec.relocs {
            let patch_off = base_off + r.offset as usize;
            let pc_vm = vm_base + patch_off as u64;
            let target_vm = if let Some(&stub_idx) = stub_sym_set.get(&r.symbol_id) {
                vm_base + (stubs_off + stub_idx * 12) as u64
            } else {
                vm_base + sym_img_off(r.symbol_id)
            };
            let got_slot_vm = got_sym_set
                .get(&r.symbol_id)
                .map(|&idx| vm_base + (data_const_off + idx * 8) as u64)
                .unwrap_or(target_vm);

            apply_macho_reloc(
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

    // Write LINKEDIT tables
    out[fixups_off..fixups_off + fixups.len()].copy_from_slice(&fixups);
    out[exports_off..exports_off + exports_trie.len()].copy_from_slice(&exports_trie);
    for (idx, (n_strx, n_type, n_sect, n_desc, n_value)) in sym_entries.iter().enumerate() {
        let base = symoff + idx * 16;
        write_u32(&mut out, base, *n_strx);
        out[base + 4] = *n_type;
        out[base + 5] = *n_sect;
        write_u16(&mut out, base + 6, *n_desc);
        write_u64(&mut out, base + 8, *n_value);
    }
    out[stroff..stroff + strtab.len()].copy_from_slice(&strtab);
    for (i, &sym_id) in stub_syms.iter().enumerate() {
        let sidx = imp_sym_indices.get(&sym_id).copied().unwrap_or(0);
        write_u32(&mut out, indirectsymoff + i * 4, sidx);
    }
    for (i, &sym_id) in got_syms.iter().enumerate() {
        let sidx = imp_sym_indices.get(&sym_id).copied().unwrap_or(0);
        write_u32(&mut out, indirectsymoff + (stub_syms.len() + i) * 4, sidx);
    }

    let sig = build_adhoc_codesig(
        &out[..codesig_off],
        ident,
        text_seg_size as u64,
        u64::from(!as_dylib),
    );
    out[codesig_off..codesig_off + sig.len()].copy_from_slice(&sig);

    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn write_section64(
    dst: &mut [u8],
    sectname: &str,
    segname: &str,
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    flags: u32,
    reserved1: u32,
    reserved2: u32,
) {
    write_fixed16(dst, 0, sectname);
    write_fixed16(dst, 16, segname);
    write_u64(dst, 32, addr);
    write_u64(dst, 40, size);
    write_u32(dst, 48, offset);
    write_u32(dst, 52, align);
    write_u32(dst, 64, flags);
    write_u32(dst, 68, reserved1);
    write_u32(dst, 72, reserved2);
}

fn build_chained_fixups(
    data_const_off: u64,
    imports: &[(String, u32)],
    seg_count: usize,
    data_const_seg_idx: usize,
    has_data_const: bool,
) -> Vec<u8> {
    let starts_offset = 32u32;
    let starts_header_len = 4 + seg_count * 4;
    let seg_info_len = if has_data_const { 24usize } else { 0usize };
    let imports_offset = starts_offset + (starts_header_len + seg_info_len) as u32;
    let mut syms = vec![0u8];
    let mut import_words = Vec::with_capacity(imports.len());
    for (name, lib_ord) in imports {
        let off = syms.len() as u32;
        syms.extend_from_slice(name.as_bytes());
        syms.push(0);
        import_words.push((*lib_ord & 0xFF) | (off << 9));
    }
    let symbols_offset = imports_offset + (imports.len() * 4) as u32;
    let total_len = align_up(symbols_offset as usize + syms.len(), 8);
    let mut b = vec![0u8; total_len];

    write_u32(&mut b, 0, 0);
    write_u32(&mut b, 4, starts_offset);
    write_u32(&mut b, 8, imports_offset);
    write_u32(&mut b, 12, symbols_offset);
    write_u32(&mut b, 16, imports.len() as u32);
    write_u32(&mut b, 20, 1); // DYLD_CHAINED_IMPORT
    write_u32(&mut b, 24, 0);

    let s = starts_offset as usize;
    write_u32(&mut b, s, seg_count as u32);
    if has_data_const {
        write_u32(
            &mut b,
            s + 4 + data_const_seg_idx * 4,
            starts_header_len as u32,
        );
        let seg = s + starts_header_len;
        write_u32(&mut b, seg, seg_info_len as u32);
        write_u16(&mut b, seg + 4, PAGE_SIZE as u16);
        write_u16(&mut b, seg + 6, 6); // DYLD_CHAINED_PTR_64_OFFSET
        write_u64(&mut b, seg + 8, data_const_off);
        write_u32(&mut b, seg + 16, 0);
        write_u16(&mut b, seg + 20, 1);
        write_u16(&mut b, seg + 22, 0);
    }

    for (i, w) in import_words.iter().enumerate() {
        write_u32(&mut b, imports_offset as usize + i * 4, *w);
    }
    b[symbols_offset as usize..symbols_offset as usize + syms.len()].copy_from_slice(&syms);
    b
}

fn apply_macho_reloc(
    out: &mut [u8],
    off: usize,
    pc_vm: u64,
    target_vm: u64,
    got_slot_vm: u64,
    kind: LinkRelocKind,
    addend: i64,
) -> Result<(), LinkError> {
    let val = (target_vm as i64).wrapping_add(addend) as u64;
    match kind {
        LinkRelocKind::MachoArm64Branch26 => {
            let diff = ((val as i64) - (pc_vm as i64)) >> 2;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFC00_0000) | ((diff as u32) & 0x03FF_FFFF);
            write_u32(out, off, insn);
        }
        LinkRelocKind::MachoArm64Page21 => {
            let page_diff = (((val & !0xFFF) as i64) - ((pc_vm & !0xFFF) as i64)) >> 12;
            let imm = page_diff as u32;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0x9F00_001F) | ((imm & 0x3) << 29) | (((imm >> 2) & 0x7_FFFF) << 5);
            write_u32(out, off, insn);
        }
        LinkRelocKind::MachoArm64Pageoff12 => {
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            let shift = if (insn & 0x3B00_0000) == 0x3900_0000 {
                let size = (insn >> 30) & 3;
                if (insn & 0x0480_0000) == 0x0480_0000 && size == 0 {
                    4
                } else {
                    size
                }
            } else {
                0
            };
            let imm12 = ((val & 0xFFF) as u32) >> shift;
            insn = (insn & 0xFFC0_03FF) | (imm12 << 10);
            write_u32(out, off, insn);
        }
        LinkRelocKind::MachoArm64GotLoadPage21 => {
            let page_diff = (((got_slot_vm & !0xFFF) as i64) - ((pc_vm & !0xFFF) as i64)) >> 12;
            let imm = page_diff as u32;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0x9F00_001F) | ((imm & 0x3) << 29) | (((imm >> 2) & 0x7_FFFF) << 5);
            write_u32(out, off, insn);
        }
        LinkRelocKind::MachoArm64GotLoadPageoff12 => {
            let imm12 = ((got_slot_vm & 0xFFF) as u32) >> 3;
            let mut insn = u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
            insn = (insn & 0xFFC0_03FF) | (imm12 << 10);
            write_u32(out, off, insn);
        }
        LinkRelocKind::MachoArm64PointerToGot => {
            let diff = (got_slot_vm as i64 - pc_vm as i64) as i32;
            write_u32(out, off, diff as u32);
        }
        LinkRelocKind::MachoArm64Unsigned64 => {
            let existing = u64::from_le_bytes(out[off..off + 8].try_into().unwrap());
            write_u64(out, off, val.wrapping_add(existing));
        }
        other => {
            return Err(LinkError::new(format!(
                "unexpected relocation {other:?} in Mach-O linker"
            )));
        }
    }
    Ok(())
}
