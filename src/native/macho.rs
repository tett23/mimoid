use super::{NativeObject, RelocKind, RelocTarget, sha256};
use std::collections::BTreeMap;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const CPU_TYPE_ARM64: u32 = 0x0100_000C;
const CPU_SUBTYPE_ARM64_ALL: u32 = 0x0000_0000;
const MH_OBJECT: u32 = 1;
const MH_EXECUTE: u32 = 2;

const LC_SYMTAB: u32 = 0x02;
const LC_DYSYMTAB: u32 = 0x0B;
const LC_LOAD_DYLINKER: u32 = 0x0E;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_MAIN: u32 = 0x8000_0028;
const LC_LOAD_DYLIB: u32 = 0x0C;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;
const LC_DYLD_EXPORTS_TRIE: u32 = 0x8000_0033;

const PAGE_SIZE: usize = 0x4000; // 16 KiB on Apple Silicon
const TEXT_VM_BASE: u64 = 0x1_0000_0000;

pub fn emit_macho_obj(obj: &NativeObject) -> Vec<u8> {
    let text_align = 4;
    let rodata_align = 8;
    let data_align = 8;

    let mut text = obj.text.clone();
    // Collect symbols and undefined externs.
    let mut sym_map: BTreeMap<String, usize> = BTreeMap::new();
    for s in &obj.symbols {
        sym_map.insert(s.name.clone(), s.offset);
    }

    // Build Mach-O relocs for __TEXT,__text.
    #[derive(Clone)]
    struct MachoSym {
        name: String,
        n_type: u8,
        n_sect: u8,
        n_value: u64,
    }

    let mut nsyms: Vec<MachoSym> = Vec::new();
    let mut nsym_index: BTreeMap<String, u32> = BTreeMap::new();

    // Local / global defined symbols in __TEXT,__text (sect 1).
    let mut locals = Vec::new();
    let mut globals = Vec::new();
    for s in &obj.symbols {
        let entry = MachoSym {
            name: s.name.clone(),
            n_type: if s.is_global { 0x0F } else { 0x0E }, // N_SECT | optional N_EXT
            n_sect: 1,
            n_value: s.offset as u64,
        };
        if s.is_global {
            globals.push(entry);
        } else {
            locals.push(entry);
        }
    }

    // Section offsets inside MH_OBJECT.
    let has_rodata = !obj.rodata.is_empty();
    let has_data = obj.data_size > 0;
    let nsects: u32 = 1 + u32::from(has_rodata) + u32::from(has_data);
    let rodata_sect: u8 = if has_rodata { 2 } else { 0 };
    let data_sect: u8 = if has_data {
        2 + u8::from(has_rodata)
    } else {
        0
    };

    // Section pseudo-symbols for rodata/data relocs so external Mach-O relocs work cleanly.
    if has_rodata {
        locals.push(MachoSym {
            name: "L__mimoid_rodata".to_owned(),
            n_type: 0x0E,
            n_sect: rodata_sect,
            n_value: 0, // filled after layout
        });
    }
    if has_data {
        locals.push(MachoSym {
            name: "L__mimoid_data".to_owned(),
            n_type: 0x0E,
            n_sect: data_sect,
            n_value: 0,
        });
    }

    let mut undefs = Vec::new();
    for imp in &obj.extern_imports {
        undefs.push(MachoSym {
            name: imp.clone(),
            n_type: 0x01, // N_UNDF | N_EXT
            n_sect: 0,
            n_value: 0,
        });
    }

    let nlocalsym = locals.len() as u32;
    let nextdefsym = globals.len() as u32;
    let nundefsym = undefs.len() as u32;

    for s in locals.into_iter().chain(globals).chain(undefs) {
        let idx = nsyms.len() as u32;
        nsym_index.insert(s.name.clone(), idx);
        nsyms.push(s);
    }

    // Layout: header (32) + LC_SEGMENT_64 (72 + 80*nsects) + LC_BUILD_VERSION (24) + LC_SYMTAB (24) + LC_DYSYMTAB (80)
    let seg_cmd_size = 72 + 80 * nsects;
    let sizeofcmds = seg_cmd_size + 24 + 24 + 80;
    let raw_start = 32 + sizeofcmds as usize;

    let text_off = align_up(raw_start, text_align);
    let mut pos = text_off + text.len();
    let rodata_off = if has_rodata {
        let o = align_up(pos, rodata_align);
        pos = o + obj.rodata.len();
        o
    } else {
        pos
    };
    let data_off = if has_data {
        let o = align_up(pos, data_align);
        pos = o + obj.data_size;
        o
    } else {
        pos
    };

    let rodata_vm = (rodata_off - text_off) as u64;
    let data_vm = (data_off - text_off) as u64;
    if has_rodata && let Some(&idx) = nsym_index.get("L__mimoid_rodata") {
        nsyms[idx as usize].n_value = rodata_vm;
    }
    if has_data && let Some(&idx) = nsym_index.get("L__mimoid_data") {
        nsyms[idx as usize].n_value = data_vm;
    }

    // Resolve internal relocations or emit Mach-O reloc entries.
    let mut macho_relocs: Vec<(u32, u32)> = Vec::new();
    for r in &obj.relocs {
        match r.kind {
            RelocKind::Aarch64Call26 | RelocKind::Aarch64Jump26 => {
                if let RelocTarget::Func(name) = &r.target {
                    if let Some(&target_off) = sym_map.get(name) {
                        let diff_words = (target_off as isize - r.offset as isize) >> 2;
                        patch_arm64_b26(&mut text, r.offset, diff_words as i32);
                    } else if let Some(&sym_idx) = nsym_index.get(name) {
                        // ARM64_RELOC_BRANCH26 (type=2), length=2 (4 bytes), pcrel=1, extern=1
                        let info =
                            (sym_idx & 0x00FF_FFFF) | (1 << 24) | (2 << 25) | (1 << 27) | (2 << 28);
                        macho_relocs.push((r.offset as u32, info));
                    }
                }
            }
            RelocKind::Aarch64AdrpAddPage21 => {
                let (sym_name, addend) = match &r.target {
                    RelocTarget::Rodata(off) => ("L__mimoid_rodata", *off as u64),
                    RelocTarget::Data(off) => ("L__mimoid_data", *off as u64),
                    RelocTarget::Func(_) => continue,
                };
                if let Some(&sym_idx) = nsym_index.get(sym_name) {
                    // Addend embedded via ARM64_RELOC_ADDEND (type=10) if nonzero, followed by PAGE21 + PAGEOFF12.
                    if addend != 0 {
                        let info_add = ((addend as u32) & 0x00FF_FFFF) | (2 << 25) | (10 << 28);
                        macho_relocs.push((r.offset as u32, info_add));
                    }
                    // ARM64_RELOC_PAGE21 (type=3, pcrel=1, len=2, extern=1)
                    let info_p21 =
                        (sym_idx & 0x00FF_FFFF) | (1 << 24) | (2 << 25) | (1 << 27) | (3 << 28);
                    macho_relocs.push((r.offset as u32, info_p21));
                    if addend != 0 {
                        let info_add2 = ((addend as u32) & 0x00FF_FFFF) | (2 << 25) | (10 << 28);
                        macho_relocs.push(((r.offset + 4) as u32, info_add2));
                    }
                    // ARM64_RELOC_PAGEOFF12 (type=4, pcrel=0, len=2, extern=1)
                    let info_po12 = (sym_idx & 0x00FF_FFFF) | (2 << 25) | (1 << 27) | (4 << 28);
                    macho_relocs.push(((r.offset + 4) as u32, info_po12));
                }
            }
            _ => {}
        }
    }

    let reloff = align_up(pos, 4);
    let reloc_bytes = macho_relocs.len() * 8;
    let symoff = align_up(reloff + reloc_bytes, 8);
    let mut strtab = vec![0u8];
    let mut str_offs = Vec::with_capacity(nsyms.len());
    for s in &nsyms {
        str_offs.push(strtab.len() as u32);
        strtab.extend_from_slice(s.name.as_bytes());
        strtab.push(0);
    }
    let stroff = symoff + nsyms.len() * 16;
    let total_size = stroff + strtab.len();

    let mut out = vec![0u8; total_size];
    // Mach-O 64 header
    write_u32_le(&mut out, 0, MH_MAGIC_64);
    write_u32_le(&mut out, 4, CPU_TYPE_ARM64);
    write_u32_le(&mut out, 8, CPU_SUBTYPE_ARM64_ALL);
    write_u32_le(&mut out, 12, MH_OBJECT);
    write_u32_le(&mut out, 16, 4); // ncmds
    write_u32_le(&mut out, 20, sizeofcmds);
    write_u32_le(&mut out, 24, 0x2000); // MH_SUBSECTIONS_VIA_SYMBOLS

    let mut lc = 32;
    // LC_SEGMENT_64 ""
    let vmsize = (pos - text_off) as u64;
    write_u32_le(&mut out, lc, LC_SEGMENT_64);
    write_u32_le(&mut out, lc + 4, seg_cmd_size);
    write_u64_le(&mut out, lc + 24, 0); // vmaddr
    write_u64_le(&mut out, lc + 32, vmsize);
    write_u64_le(&mut out, lc + 40, text_off as u64);
    write_u64_le(&mut out, lc + 48, vmsize);
    write_u32_le(&mut out, lc + 56, 7); // maxprot rwx
    write_u32_le(&mut out, lc + 60, 7); // initprot rwx
    write_u32_le(&mut out, lc + 64, nsects);
    let mut sec = lc + 72;
    write_section_64(
        &mut out,
        sec,
        b"__text",
        b"__TEXT",
        0,
        text.len() as u64,
        text_off as u32,
        2,
        reloff as u32,
        macho_relocs.len() as u32,
        0x8000_0400,
    );
    sec += 80;
    if has_rodata {
        write_section_64(
            &mut out,
            sec,
            b"__const",
            b"__TEXT",
            rodata_vm,
            obj.rodata.len() as u64,
            rodata_off as u32,
            3,
            0,
            0,
            0,
        );
        sec += 80;
    }
    if has_data {
        write_section_64(
            &mut out,
            sec,
            b"__data",
            b"__DATA",
            data_vm,
            obj.data_size as u64,
            data_off as u32,
            3,
            0,
            0,
            0,
        );
    }
    lc += seg_cmd_size as usize;

    // LC_BUILD_VERSION (macOS 15.0 = 0x000F0000)
    write_u32_le(&mut out, lc, LC_BUILD_VERSION);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, 1); // PLATFORM_MACOS
    write_u32_le(&mut out, lc + 12, 0x000F_0000);
    write_u32_le(&mut out, lc + 16, 0x000F_0000);
    write_u32_le(&mut out, lc + 20, 0);
    lc += 24;

    // LC_SYMTAB
    write_u32_le(&mut out, lc, LC_SYMTAB);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, symoff as u32);
    write_u32_le(&mut out, lc + 12, nsyms.len() as u32);
    write_u32_le(&mut out, lc + 16, stroff as u32);
    write_u32_le(&mut out, lc + 20, strtab.len() as u32);
    lc += 24;

    // LC_DYSYMTAB
    write_u32_le(&mut out, lc, LC_DYSYMTAB);
    write_u32_le(&mut out, lc + 4, 80);
    write_u32_le(&mut out, lc + 8, 0); // ilocalsym
    write_u32_le(&mut out, lc + 12, nlocalsym);
    write_u32_le(&mut out, lc + 16, nlocalsym); // iextdefsym
    write_u32_le(&mut out, lc + 20, nextdefsym);
    write_u32_le(&mut out, lc + 24, nlocalsym + nextdefsym); // iundefsym
    write_u32_le(&mut out, lc + 28, nundefsym);

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    if has_rodata {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }
    for (idx, (roff, rinfo)) in macho_relocs.iter().enumerate() {
        write_u32_le(&mut out, reloff + idx * 8, *roff);
        write_u32_le(&mut out, reloff + idx * 8 + 4, *rinfo);
    }
    for (idx, s) in nsyms.iter().enumerate() {
        let base = symoff + idx * 16;
        write_u32_le(&mut out, base, str_offs[idx]);
        out[base + 4] = s.n_type;
        out[base + 5] = s.n_sect;
        write_u64_le(&mut out, base + 8, s.n_value);
    }
    out[stroff..stroff + strtab.len()].copy_from_slice(&strtab);
    out
}

/// Emits a standalone ad-hoc signed ARM64 Mach-O executable (`MH_EXECUTE`) with zero external tools.
pub fn emit_macho_exe(obj: &NativeObject) -> Vec<u8> {
    let mut text = obj.text.clone();
    let imports = if obj.extern_imports.is_empty() {
        vec!["_exit".to_owned(), "_mmap".to_owned(), "_write".to_owned()]
    } else {
        obj.extern_imports.clone()
    };

    // Load commands layout:
    // 0: LC_SEGMENT_64 __PAGEZERO (72)
    // 1: LC_SEGMENT_64 __TEXT (72 + 80 * n_text_sects) -> __text, __stubs, optional __cstring
    // 2: LC_SEGMENT_64 __DATA_CONST (72 + 80) -> __got
    // 3: LC_SEGMENT_64 __DATA (72 + 80) -> __data
    // 4: LC_SEGMENT_64 __LINKEDIT (72)
    // 5: LC_DYLD_CHAINED_FIXUPS (16)
    // 6: LC_DYLD_EXPORTS_TRIE (16)
    // 7: LC_SYMTAB (24)
    // 8: LC_DYSYMTAB (80)
    // 9: LC_LOAD_DYLINKER (32: "/usr/lib/dyld")
    // 10: LC_BUILD_VERSION (24)
    // 11: LC_MAIN (24)
    // 12: LC_LOAD_DYLIB (56: "/usr/lib/libSystem.B.dylib")
    // 13: LC_CODE_SIGNATURE (16)
    let has_rodata = !obj.rodata.is_empty();
    let n_text_sects = 2 + u32::from(has_rodata);
    let text_seg_cmd_sz = 72 + 80 * n_text_sects;
    let sizeofcmds: u32 = 72
        + text_seg_cmd_sz
        + (72 + 80)
        + (72 + 80)
        + 72
        + 16
        + 16
        + 24
        + 80
        + 32
        + 24
        + 24
        + 56
        + 16;
    let ncmds: u32 = 14;

    let header_end = 32 + sizeofcmds as usize;
    let text_off = align_up(header_end, 4);
    let stubs_off = align_up(text_off + text.len(), 4);
    let stubs_len = imports.len() * 12;
    let rodata_off = align_up(stubs_off + stubs_len, 8);
    let text_end = rodata_off + obj.rodata.len();
    let text_seg_size = align_up(text_end, PAGE_SIZE);

    let data_const_off = text_seg_size;
    let got_size = imports.len() * 8;
    let data_const_seg_size = PAGE_SIZE;

    let data_off = data_const_off + data_const_seg_size;
    let data_seg_size = PAGE_SIZE;

    let linkedit_off = data_off + data_seg_size;

    let text_vm = TEXT_VM_BASE + text_off as u64;
    let stubs_vm = TEXT_VM_BASE + stubs_off as u64;
    let rodata_vm = TEXT_VM_BASE + rodata_off as u64;
    let data_const_vm = TEXT_VM_BASE + data_const_off as u64;
    let data_vm = TEXT_VM_BASE + data_off as u64;
    let linkedit_vm = TEXT_VM_BASE + linkedit_off as u64;

    let mut sym_vm: BTreeMap<String, u64> = BTreeMap::new();
    for s in &obj.symbols {
        sym_vm.insert(
            s.name.clone(),
            TEXT_VM_BASE + text_off as u64 + s.offset as u64,
        );
    }
    for (idx, imp) in imports.iter().enumerate() {
        sym_vm.insert(imp.clone(), stubs_vm + (idx * 12) as u64);
    }

    // Patch all relocations directly.
    for r in &obj.relocs {
        let insn_vm = text_vm + r.offset as u64;
        match r.kind {
            RelocKind::Aarch64Call26 | RelocKind::Aarch64Jump26 => {
                if let RelocTarget::Func(name) = &r.target
                    && let Some(&target_vm) = sym_vm.get(name)
                {
                    let diff_words = (target_vm as i64 - insn_vm as i64) >> 2;
                    patch_arm64_b26(&mut text, r.offset, diff_words as i32);
                }
            }
            RelocKind::Aarch64AdrpAddPage21 => {
                let target_vm = match &r.target {
                    RelocTarget::Rodata(off) => rodata_vm + *off as u64,
                    RelocTarget::Data(off) => data_vm + *off as u64,
                    RelocTarget::Func(name) => sym_vm.get(name).copied().unwrap_or(text_vm),
                };
                patch_arm64_adrp_add(&mut text, r.offset, insn_vm, target_vm);
            }
            _ => {}
        }
    }

    // Build __TEXT,__stubs: adrp x16, got@PAGE; ldr x16, [x16, got@PAGEOFF]; br x16
    let mut stubs = Vec::with_capacity(stubs_len);
    for idx in 0..imports.len() {
        let stub_vm = stubs_vm + (idx * 12) as u64;
        let got_vm = data_const_vm + (idx * 8) as u64;
        let page_diff = ((got_vm & !0xFFF) as i64 - (stub_vm & !0xFFF) as i64) >> 12;
        let immlo = ((page_diff as u32) & 0x3) << 29;
        let immhi = (((page_diff as u32) >> 2) & 0x7_FFFF) << 5;
        let adrp = 0x9000_0010 | immlo | immhi;
        let pageoff = (got_vm & 0xFFF) as u32;
        let ldr = 0xF940_0210 | ((pageoff / 8) << 10);
        let br = 0xD61F_0200u32;
        stubs.extend_from_slice(&adrp.to_le_bytes());
        stubs.extend_from_slice(&ldr.to_le_bytes());
        stubs.extend_from_slice(&br.to_le_bytes());
    }

    // Build __LINKEDIT payloads: chained fixups, minimal exports trie (empty), symtab, indirectsymtab, codesig.
    let fixups = build_chained_fixups(data_const_off as u64, &imports);
    let fixups_off = linkedit_off;
    let exports_off = align_up(fixups_off + fixups.len(), 8);
    let exports_trie = [0u8; 8];
    let symoff = exports_off + exports_trie.len();
    let nsyms = 1 + imports.len(); // __mh_execute_header + undefined imports
    let mut strtab = vec![0u8];
    let mh_name_off = strtab.len() as u32;
    strtab.extend_from_slice(b"__mh_execute_header\0");
    let mut imp_name_offs = Vec::with_capacity(imports.len());
    for imp in &imports {
        imp_name_offs.push(strtab.len() as u32);
        strtab.extend_from_slice(imp.as_bytes());
        strtab.push(0);
    }
    let indirectsymoff = align_up(symoff + nsyms * 16, 4);
    let nindirectsyms = imports.len() * 2; // stubs + got
    let stroff = indirectsymoff + nindirectsyms * 4;
    let codesig_off = align_up(stroff + strtab.len(), 16);

    // Pre-compute CodeDirectory length so we know final codesig_size & linkedit size.
    let n_code_slots = codesig_off.div_ceil(4096);
    let ident = b"mimoid.out\0";
    let cd_header_len = 88usize;
    let hash_off = cd_header_len + ident.len();
    let cd_len = hash_off + n_code_slots * 32;
    let codesig_size = 12 + 8 + cd_len;
    let total_file_size = codesig_off + codesig_size;
    let linkedit_file_size = total_file_size - linkedit_off;
    let linkedit_vm_size = align_up(linkedit_file_size, PAGE_SIZE);

    let mut out = vec![0u8; total_file_size];
    // Header
    write_u32_le(&mut out, 0, MH_MAGIC_64);
    write_u32_le(&mut out, 4, CPU_TYPE_ARM64);
    write_u32_le(&mut out, 8, CPU_SUBTYPE_ARM64_ALL);
    write_u32_le(&mut out, 12, MH_EXECUTE);
    write_u32_le(&mut out, 16, ncmds);
    write_u32_le(&mut out, 20, sizeofcmds);
    write_u32_le(&mut out, 24, 0x0020_0085); // MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | MH_PIE

    let mut lc = 32;
    // 0: __PAGEZERO
    write_seg_cmd(
        &mut out,
        lc,
        72,
        b"__PAGEZERO",
        0,
        TEXT_VM_BASE,
        0,
        0,
        0,
        0,
        0,
    );
    lc += 72;

    // 1: __TEXT
    write_seg_cmd(
        &mut out,
        lc,
        text_seg_cmd_sz,
        b"__TEXT",
        TEXT_VM_BASE,
        text_seg_size as u64,
        0,
        text_seg_size as u64,
        5,
        5,
        n_text_sects,
    );
    let mut sec = lc + 72;
    write_section_64(
        &mut out,
        sec,
        b"__text",
        b"__TEXT",
        text_vm,
        text.len() as u64,
        text_off as u32,
        2,
        0,
        0,
        0x8000_0400,
    );
    sec += 80;
    write_section_64_res(
        &mut out,
        sec,
        b"__stubs",
        b"__TEXT",
        stubs_vm,
        stubs_len as u64,
        stubs_off as u32,
        2,
        0x8000_0408,
        0,
        12,
    );
    sec += 80;
    if has_rodata {
        write_section_64(
            &mut out,
            sec,
            b"__cstring",
            b"__TEXT",
            rodata_vm,
            obj.rodata.len() as u64,
            rodata_off as u32,
            3,
            0,
            0,
            0,
        );
    }
    lc += text_seg_cmd_sz as usize;

    // 2: __DATA_CONST (__got): initprot=RW (3) + SG_READ_ONLY (0x10) so dyld can patch fixups then mprotect RO
    write_seg_cmd(
        &mut out,
        lc,
        72 + 80,
        b"__DATA_CONST",
        data_const_vm,
        data_const_seg_size as u64,
        data_const_off as u64,
        data_const_seg_size as u64,
        3,
        3,
        1,
    );
    write_u32_le(&mut out, lc + 68, 0x10); // SG_READ_ONLY
    write_section_64(
        &mut out,
        lc + 72,
        b"__got",
        b"__DATA_CONST",
        data_const_vm,
        got_size as u64,
        data_const_off as u32,
        3,
        0,
        0,
        0x06,
    );
    write_u32_le(&mut out, lc + 72 + 68, imports.len() as u32); // reserved1 = start in indirect symtab
    lc += 72 + 80;

    // 3: __DATA (__data)
    write_seg_cmd(
        &mut out,
        lc,
        72 + 80,
        b"__DATA",
        data_vm,
        data_seg_size as u64,
        data_off as u64,
        data_seg_size as u64,
        3,
        3,
        1,
    );
    write_section_64(
        &mut out,
        lc + 72,
        b"__data",
        b"__DATA",
        data_vm,
        obj.data_size.max(8) as u64,
        data_off as u32,
        3,
        0,
        0,
        0,
    );
    lc += 72 + 80;

    // 4: __LINKEDIT
    write_seg_cmd(
        &mut out,
        lc,
        72,
        b"__LINKEDIT",
        linkedit_vm,
        linkedit_vm_size as u64,
        linkedit_off as u64,
        linkedit_file_size as u64,
        1,
        1,
        0,
    );
    lc += 72;

    // 5: LC_DYLD_CHAINED_FIXUPS
    write_u32_le(&mut out, lc, LC_DYLD_CHAINED_FIXUPS);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, fixups_off as u32);
    write_u32_le(&mut out, lc + 12, fixups.len() as u32);
    lc += 16;

    // 6: LC_DYLD_EXPORTS_TRIE
    write_u32_le(&mut out, lc, LC_DYLD_EXPORTS_TRIE);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, exports_off as u32);
    write_u32_le(&mut out, lc + 12, 0);
    lc += 16;

    // 7: LC_SYMTAB
    write_u32_le(&mut out, lc, LC_SYMTAB);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, symoff as u32);
    write_u32_le(&mut out, lc + 12, nsyms as u32);
    write_u32_le(&mut out, lc + 16, stroff as u32);
    write_u32_le(&mut out, lc + 20, strtab.len() as u32);
    lc += 24;

    // 8: LC_DYSYMTAB
    write_u32_le(&mut out, lc, LC_DYSYMTAB);
    write_u32_le(&mut out, lc + 4, 80);
    write_u32_le(&mut out, lc + 16, 0); // iextdefsym = 0
    write_u32_le(&mut out, lc + 20, 1); // nextdefsym = 1
    write_u32_le(&mut out, lc + 24, 1); // iundefsym = 1
    write_u32_le(&mut out, lc + 28, imports.len() as u32); // nundefsym
    write_u32_le(&mut out, lc + 56, indirectsymoff as u32);
    write_u32_le(&mut out, lc + 60, nindirectsyms as u32);
    lc += 80;

    // 9: LC_LOAD_DYLINKER ("/usr/lib/dyld")
    write_u32_le(&mut out, lc, LC_LOAD_DYLINKER);
    write_u32_le(&mut out, lc + 4, 32);
    write_u32_le(&mut out, lc + 8, 12);
    out[lc + 12..lc + 26].copy_from_slice(b"/usr/lib/dyld\0");
    lc += 32;

    // 10: LC_BUILD_VERSION
    write_u32_le(&mut out, lc, LC_BUILD_VERSION);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, 1);
    write_u32_le(&mut out, lc + 12, 0x000F_0000);
    write_u32_le(&mut out, lc + 16, 0x000F_0000);
    write_u32_le(&mut out, lc + 20, 0);
    lc += 24;

    // 11: LC_MAIN
    let entryoff = (text_off + obj.entry_offset.unwrap_or(0)) as u64;
    write_u32_le(&mut out, lc, LC_MAIN);
    write_u32_le(&mut out, lc + 4, 24);
    write_u64_le(&mut out, lc + 8, entryoff);
    write_u64_le(&mut out, lc + 16, 0);
    lc += 24;

    // 12: LC_LOAD_DYLIB ("/usr/lib/libSystem.B.dylib")
    write_u32_le(&mut out, lc, LC_LOAD_DYLIB);
    write_u32_le(&mut out, lc + 4, 56);
    write_u32_le(&mut out, lc + 8, 24); // name offset
    write_u32_le(&mut out, lc + 12, 2); // timestamp
    write_u32_le(&mut out, lc + 16, 0x054F_0000); // current version
    write_u32_le(&mut out, lc + 20, 0x0001_0000); // compat version 1.0.0
    out[lc + 24..lc + 51].copy_from_slice(b"/usr/lib/libSystem.B.dylib\0");
    lc += 56;

    // 13: LC_CODE_SIGNATURE
    write_u32_le(&mut out, lc, LC_CODE_SIGNATURE);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, codesig_off as u32);
    write_u32_le(&mut out, lc + 12, codesig_size as u32);

    // Copy sections into place.
    out[text_off..text_off + text.len()].copy_from_slice(&text);
    out[stubs_off..stubs_off + stubs.len()].copy_from_slice(&stubs);
    if has_rodata {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }

    // Write DYLD_CHAINED_PTR_64_BIND entries into __DATA_CONST,__got.
    for idx in 0..imports.len() {
        let next = if idx + 1 < imports.len() { 2u64 } else { 0u64 }; // stride of 8 = 2*4 bytes
        let bind_val: u64 = (1u64 << 63) | (next << 51) | (idx as u64);
        write_u64_le(&mut out, data_const_off + idx * 8, bind_val);
    }

    // Write __LINKEDIT sections before hashing for CodeDirectory.
    out[fixups_off..fixups_off + fixups.len()].copy_from_slice(&fixups);
    // Symbol 0: __mh_execute_header
    write_u32_le(&mut out, symoff, mh_name_off);
    out[symoff + 4] = 0x0F; // N_SECT | N_EXT
    out[symoff + 5] = 1;
    write_u16_le(&mut out, symoff + 6, 0x0010);
    write_u64_le(&mut out, symoff + 8, TEXT_VM_BASE);
    // Undefined import symbols (indices 1..=imports.len())
    for (idx, &name_off) in imp_name_offs.iter().enumerate() {
        let base = symoff + (1 + idx) * 16;
        write_u32_le(&mut out, base, name_off);
        out[base + 4] = 0x01; // N_UNDF | N_EXT
        out[base + 5] = 0;
        write_u16_le(&mut out, base + 6, 0x0100); // library ordinal 1
        write_u64_le(&mut out, base + 8, 0);
    }
    // Indirect symbol table: stubs[0..n], got[0..n]
    for idx in 0..imports.len() {
        let sym_idx = (1 + idx) as u32;
        write_u32_le(&mut out, indirectsymoff + idx * 4, sym_idx);
        write_u32_le(
            &mut out,
            indirectsymoff + (imports.len() + idx) * 4,
            sym_idx,
        );
    }
    out[stroff..stroff + strtab.len()].copy_from_slice(&strtab);

    // Build ad-hoc SHA-256 CodeSignature (SuperBlob + CodeDirectory).
    let sig = build_adhoc_codesig(&out[..codesig_off], ident, text_seg_size as u64);
    debug_assert_eq!(sig.len(), codesig_size);
    out[codesig_off..codesig_off + sig.len()].copy_from_slice(&sig);
    out
}

fn build_chained_fixups(data_const_off: u64, imports: &[String]) -> Vec<u8> {
    // dyld_chained_fixups_header (28 bytes), aligned to 32 bytes for starts_in_image.
    let starts_offset = 32u32;
    // 5 segments: __PAGEZERO, __TEXT, __DATA_CONST (idx 2), __DATA, __LINKEDIT
    let starts_header_len = 4 + 5 * 4; // 24 bytes -> seg 2 starts at offset 24
    let seg_info_len = 24usize;
    let imports_offset = starts_offset + (starts_header_len + seg_info_len) as u32;
    let mut syms = vec![0u8];
    let mut import_words = Vec::with_capacity(imports.len());
    for name in imports {
        let off = syms.len() as u32;
        syms.extend_from_slice(name.as_bytes());
        syms.push(0);
        // dyld_chained_import: lib_ordinal=1 (bits 0..7), weak=0 (bit 8), name_offset (bits 9..31)
        import_words.push(1u32 | (off << 9));
    }
    let symbols_offset = imports_offset + (imports.len() * 4) as u32;
    let total_len = align_up(symbols_offset as usize + syms.len(), 8);
    let mut b = vec![0u8; total_len];

    write_u32_le(&mut b, 0, 0); // fixups_version = 0
    write_u32_le(&mut b, 4, starts_offset);
    write_u32_le(&mut b, 8, imports_offset);
    write_u32_le(&mut b, 12, symbols_offset);
    write_u32_le(&mut b, 16, imports.len() as u32);
    write_u32_le(&mut b, 20, 1); // DYLD_CHAINED_IMPORT
    write_u32_le(&mut b, 24, 0);

    // starts_in_image
    let s = starts_offset as usize;
    write_u32_le(&mut b, s, 5); // seg_count
    write_u32_le(&mut b, s + 12, starts_header_len as u32); // seg_info_offset[2]

    // dyld_chained_starts_in_segment for __DATA_CONST
    let seg = s + starts_header_len;
    write_u32_le(&mut b, seg, seg_info_len as u32);
    write_u16_le(&mut b, seg + 4, PAGE_SIZE as u16);
    write_u16_le(&mut b, seg + 6, 6); // DYLD_CHAINED_PTR_64_OFFSET
    write_u64_le(&mut b, seg + 8, data_const_off);
    write_u32_le(&mut b, seg + 16, 0); // max_valid_pointer
    write_u16_le(&mut b, seg + 20, 1); // page_count
    write_u16_le(&mut b, seg + 22, 0); // page_start[0] = 0

    for (i, w) in import_words.iter().enumerate() {
        write_u32_le(&mut b, imports_offset as usize + i * 4, *w);
    }
    b[symbols_offset as usize..symbols_offset as usize + syms.len()].copy_from_slice(&syms);
    b
}

fn build_adhoc_codesig(image: &[u8], ident: &[u8], exec_seg_limit: u64) -> Vec<u8> {
    let code_limit = image.len();
    let n_code_slots = code_limit.div_ceil(4096);
    let cd_header_len = 88usize;
    let hash_off = cd_header_len + ident.len();
    let cd_len = hash_off + n_code_slots * 32;
    let total_len = 12 + 8 + cd_len;

    let mut b = Vec::with_capacity(total_len);
    // SuperBlob header (big endian)
    b.extend_from_slice(&0xFADE_0CC0u32.to_be_bytes());
    b.extend_from_slice(&(total_len as u32).to_be_bytes());
    b.extend_from_slice(&1u32.to_be_bytes()); // count = 1
    b.extend_from_slice(&0u32.to_be_bytes()); // CSSLOT_CODEDIRECTORY
    b.extend_from_slice(&20u32.to_be_bytes()); // offset = 20

    // CodeDirectory header (version 0x20400, big endian)
    b.extend_from_slice(&0xFADE_0C02u32.to_be_bytes());
    b.extend_from_slice(&(cd_len as u32).to_be_bytes());
    b.extend_from_slice(&0x0002_0400u32.to_be_bytes());
    b.extend_from_slice(&0x0002_0002u32.to_be_bytes()); // CS_ADHOC | CS_LINKER_SIGNED
    b.extend_from_slice(&(hash_off as u32).to_be_bytes());
    b.extend_from_slice(&(cd_header_len as u32).to_be_bytes()); // identOffset
    b.extend_from_slice(&0u32.to_be_bytes()); // nSpecialSlots
    b.extend_from_slice(&(n_code_slots as u32).to_be_bytes());
    b.extend_from_slice(&(code_limit as u32).to_be_bytes());
    b.extend_from_slice(&[32u8, 2u8, 0u8, 12u8]); // hashSize=32, hashType=2(sha256), platform=0, pageSize=12(4096)
    b.extend_from_slice(&0u32.to_be_bytes()); // spare2
    b.extend_from_slice(&0u32.to_be_bytes()); // scatterOffset
    b.extend_from_slice(&0u32.to_be_bytes()); // teamOffset
    b.extend_from_slice(&0u32.to_be_bytes()); // spare3
    b.extend_from_slice(&0u64.to_be_bytes()); // codeLimit64
    b.extend_from_slice(&0u64.to_be_bytes()); // execSegBase
    b.extend_from_slice(&exec_seg_limit.to_be_bytes()); // execSegLimit
    b.extend_from_slice(&1u64.to_be_bytes()); // execSegFlags = CS_EXECSEG_MAIN_BINARY
    b.extend_from_slice(ident);

    for slot in 0..n_code_slots {
        let start = slot * 4096;
        let end = (start + 4096).min(code_limit);
        b.extend_from_slice(&sha256(&image[start..end]));
    }
    b
}

fn patch_arm64_b26(text: &mut [u8], off: usize, diff_words: i32) {
    let mut insn = u32::from_le_bytes([text[off], text[off + 1], text[off + 2], text[off + 3]]);
    insn = (insn & 0xFC00_0000) | ((diff_words as u32) & 0x03FF_FFFF);
    text[off..off + 4].copy_from_slice(&insn.to_le_bytes());
}

fn patch_arm64_adrp_add(text: &mut [u8], off: usize, insn_vm: u64, target_vm: u64) {
    let page_diff = ((target_vm & !0xFFF) as i64 - (insn_vm & !0xFFF) as i64) >> 12;
    let immlo = ((page_diff as u32) & 0x3) << 29;
    let immhi = (((page_diff as u32) >> 2) & 0x7_FFFF) << 5;
    let mut adrp = u32::from_le_bytes([text[off], text[off + 1], text[off + 2], text[off + 3]]);
    adrp = (adrp & 0x9F00_001F) | immlo | immhi;
    text[off..off + 4].copy_from_slice(&adrp.to_le_bytes());

    let pageoff = (target_vm & 0xFFF) as u32;
    let mut add = u32::from_le_bytes([text[off + 4], text[off + 5], text[off + 6], text[off + 7]]);
    add = (add & 0xFFC0_03FF) | (pageoff << 10);
    text[off + 4..off + 8].copy_from_slice(&add.to_le_bytes());
}

#[allow(clippy::too_many_arguments)]
fn write_seg_cmd(
    out: &mut [u8],
    lc: usize,
    cmdsize: u32,
    segname: &[u8],
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: u32,
    initprot: u32,
    nsects: u32,
) {
    write_u32_le(out, lc, LC_SEGMENT_64);
    write_u32_le(out, lc + 4, cmdsize);
    let n = segname.len().min(16);
    out[lc + 8..lc + 8 + n].copy_from_slice(&segname[..n]);
    write_u64_le(out, lc + 24, vmaddr);
    write_u64_le(out, lc + 32, vmsize);
    write_u64_le(out, lc + 40, fileoff);
    write_u64_le(out, lc + 48, filesize);
    write_u32_le(out, lc + 56, maxprot);
    write_u32_le(out, lc + 60, initprot);
    write_u32_le(out, lc + 64, nsects);
}

#[allow(clippy::too_many_arguments)]
fn write_section_64(
    out: &mut [u8],
    sec: usize,
    sectname: &[u8],
    segname: &[u8],
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    reloff: u32,
    nreloc: u32,
    flags: u32,
) {
    let sn = sectname.len().min(16);
    out[sec..sec + sn].copy_from_slice(&sectname[..sn]);
    let gn = segname.len().min(16);
    out[sec + 16..sec + 16 + gn].copy_from_slice(&segname[..gn]);
    write_u64_le(out, sec + 32, addr);
    write_u64_le(out, sec + 40, size);
    write_u32_le(out, sec + 48, offset);
    write_u32_le(out, sec + 52, align);
    write_u32_le(out, sec + 56, reloff);
    write_u32_le(out, sec + 60, nreloc);
    write_u32_le(out, sec + 64, flags);
}

#[allow(clippy::too_many_arguments)]
fn write_section_64_res(
    out: &mut [u8],
    sec: usize,
    sectname: &[u8],
    segname: &[u8],
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    flags: u32,
    res1: u32,
    res2: u32,
) {
    write_section_64(
        out, sec, sectname, segname, addr, size, offset, align, 0, 0, flags,
    );
    write_u32_le(out, sec + 68, res1);
    write_u32_le(out, sec + 72, res2);
}

fn align_up(v: usize, align: usize) -> usize {
    (v + align - 1) & !(align - 1)
}

fn write_u16_le(out: &mut [u8], off: usize, v: u16) {
    out[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

fn write_u32_le(out: &mut [u8], off: usize, v: u32) {
    out[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn write_u64_le(out: &mut [u8], off: usize, v: u64) {
    out[off..off + 8].copy_from_slice(&v.to_le_bytes());
}
