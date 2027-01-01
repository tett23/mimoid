use super::{NativeObject, RelocKind, RelocTarget, sha256};
use mimoid_ir::sym::SymMap;

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const CPU_TYPE_ARM64: u32 = 0x0100_000C;
const CPU_SUBTYPE_ARM64_ALL: u32 = 0x0000_0000;
const MH_OBJECT: u32 = 1;
const MH_EXECUTE: u32 = 2;
const MH_DYLIB: u32 = 6;

const LC_SYMTAB: u32 = 0x02;
const LC_DYSYMTAB: u32 = 0x0B;
const LC_ID_DYLIB: u32 = 0x0D;
const LC_LOAD_DYLINKER: u32 = 0x0E;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_MAIN: u32 = 0x8000_0028;
const LC_LOAD_DYLIB: u32 = 0x0C;
const LC_UUID: u32 = 0x1B;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;
const LC_DYLD_EXPORTS_TRIE: u32 = 0x8000_0033;

const PAGE_SIZE: usize = 0x4000; // 16 KiB on Apple Silicon
const GOT_SLOTS_PER_PAGE: usize = PAGE_SIZE / 8; // 2048
const DYLD_CHAINED_PTR_START_NONE: u16 = 0xFFFF;
const TEXT_VM_BASE: u64 = 0x1_0000_0000;

pub fn emit_macho_obj(obj: &NativeObject) -> Vec<u8> {
    let text_align = 4;
    let rodata_align = 8;
    let data_align = 8;

    let text = &obj.text;

    // Build Mach-O relocs for __TEXT,__text.
    #[derive(Clone)]
    struct MachoSym {
        name: String,
        n_type: u8,
        n_sect: u8,
        n_value: u64,
    }

    let mut nsyms: Vec<MachoSym> = Vec::new();
    let mut nsym_index: SymMap<u32> = SymMap::with_capacity(obj.symbols.len() + 4);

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
        nsym_index.insert(&s.name, idx);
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

    // Emit Mach-O reloc entries for all symbol references (required with MH_SUBSECTIONS_VIA_SYMBOLS).
    let mut macho_relocs: Vec<(u32, u32)> = Vec::new();
    for r in &obj.relocs {
        match r.kind {
            RelocKind::Aarch64Call26 | RelocKind::Aarch64Jump26 => {
                if let RelocTarget::Func(name) = &r.target
                    && let Some(&sym_idx) = nsym_index.get(name)
                {
                    // ARM64_RELOC_BRANCH26 (type=2), length=2 (4 bytes), pcrel=1, extern=1
                    let info =
                        (sym_idx & 0x00FF_FFFF) | (1 << 24) | (2 << 25) | (1 << 27) | (2 << 28);
                    macho_relocs.push((r.offset as u32, info));
                }
            }
            RelocKind::Aarch64AdrpAddPage21 | RelocKind::Aarch64AdrpLdrPage21 => {
                let (sym_name, addend) = match &r.target {
                    RelocTarget::Rodata(off) => ("L__mimoid_rodata", *off as u64),
                    RelocTarget::Data(off) => ("L__mimoid_data", *off as u64),
                    RelocTarget::Func(name) => (name.as_str(), 0u64),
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

    out[text_off..text_off + text.len()].copy_from_slice(text);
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
    emit_macho_image(obj, false)
}

/// Emits an ad-hoc signed ARM64 Mach-O dynamic library (`MH_DYLIB`) with zero external tools.
pub fn emit_macho_dylib(obj: &NativeObject) -> Vec<u8> {
    emit_macho_image(obj, true)
}

fn emit_macho_image(obj: &NativeObject, as_dylib: bool) -> Vec<u8> {
    let mut text = obj.text.clone();
    let imports = if obj.extern_imports.is_empty() {
        vec!["_exit".to_owned(), "_mmap".to_owned(), "_write".to_owned()]
    } else {
        obj.extern_imports.clone()
    };

    let has_rodata = !obj.rodata.is_empty();
    let n_text_sects = 2 + u32::from(has_rodata);
    let text_seg_cmd_sz = 72 + 80 * n_text_sects;
    let id_dylib_sz = 40u32; // cmd=0x0D, 24 + "libmimoid.dylib\0"(16)
    let sizeofcmds: u32 = if as_dylib {
        text_seg_cmd_sz
            + (72 + 80) // __DATA_CONST
            + (72 + 80) // __DATA
            + 72        // __LINKEDIT
            + 16        // LC_DYLD_CHAINED_FIXUPS
            + 16        // LC_DYLD_EXPORTS_TRIE
            + 24        // LC_SYMTAB
            + 80        // LC_DYSYMTAB
            + id_dylib_sz // LC_ID_DYLIB
            + 24        // LC_UUID
            + 24        // LC_BUILD_VERSION
            + 56        // LC_LOAD_DYLIB
            + 16 // LC_CODE_SIGNATURE
    } else {
        72 + text_seg_cmd_sz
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
            + 16
    };
    let ncmds: u32 = if as_dylib { 13 } else { 14 };
    let vm_base: u64 = if as_dylib { 0 } else { TEXT_VM_BASE };

    let header_end = 32 + sizeofcmds as usize;
    let text_off = align_up(header_end, 4);
    let stubs_off = align_up(text_off + text.len(), 4);
    let stubs_len = imports.len() * 12;
    let rodata_off = align_up(stubs_off + stubs_len, 8);
    let text_end = rodata_off + obj.rodata.len();
    let text_seg_size = align_up(text_end, PAGE_SIZE);

    let data_const_off = text_seg_size;
    let got_size = imports.len() * 8;
    let data_const_seg_size = align_up(got_size.max(8), PAGE_SIZE);

    let data_off = data_const_off + data_const_seg_size;
    let data_seg_size = align_up(obj.data_size.max(8), PAGE_SIZE);

    let linkedit_off = data_off + data_seg_size;

    let text_vm = vm_base + text_off as u64;
    let stubs_vm = vm_base + stubs_off as u64;
    let rodata_vm = vm_base + rodata_off as u64;
    let data_const_vm = vm_base + data_const_off as u64;
    let data_vm = vm_base + data_off as u64;
    let linkedit_vm = vm_base + linkedit_off as u64;

    let mut sym_vm: SymMap<u64> = SymMap::with_capacity(obj.symbols.len() + imports.len());
    for s in &obj.symbols {
        sym_vm.insert(&s.name, text_vm + s.offset as u64);
    }
    for (idx, imp) in imports.iter().enumerate() {
        sym_vm.insert(imp, stubs_vm + (idx * 12) as u64);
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
            RelocKind::Aarch64AdrpLdrPage21 => {
                let target_vm = match &r.target {
                    RelocTarget::Rodata(off) => rodata_vm + *off as u64,
                    RelocTarget::Data(off) => data_vm + *off as u64,
                    RelocTarget::Func(name) => sym_vm.get(name).copied().unwrap_or(text_vm),
                };
                let page_diff = ((target_vm & !0xFFF) as i64 - (insn_vm & !0xFFF) as i64) >> 12;
                let immlo = ((page_diff as u32) & 0x3) << 29;
                let immhi = (((page_diff as u32) >> 2) & 0x7_FFFF) << 5;
                let mut adrp = u32::from_le_bytes(text[r.offset..r.offset + 4].try_into().unwrap());
                adrp = (adrp & 0x9F00_001F) | immlo | immhi;
                text[r.offset..r.offset + 4].copy_from_slice(&adrp.to_le_bytes());
                let pageoff = (target_vm & 0xFFF) as u32;
                let mut ldr =
                    u32::from_le_bytes(text[r.offset + 4..r.offset + 8].try_into().unwrap());
                ldr = (ldr & 0xFFC0_03FF) | ((pageoff >> 3) << 10);
                text[r.offset + 4..r.offset + 8].copy_from_slice(&ldr.to_le_bytes());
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

    let exported_globals: Vec<(&str, u64)> = if as_dylib {
        obj.symbols
            .iter()
            .filter(|s| s.is_global)
            .map(|s| (s.name.as_str(), (text_off + s.offset) as u64))
            .collect()
    } else {
        Vec::new()
    };

    let (seg_count, dc_seg_idx) = if as_dylib { (4, 1) } else { (5, 2) };
    let fixups = build_chained_fixups(
        data_const_off as u64,
        data_const_seg_size,
        &imports,
        seg_count,
        dc_seg_idx,
    );
    let fixups_off = linkedit_off;
    let exports_off = align_up(fixups_off + fixups.len(), 8);
    let exports_trie = if as_dylib {
        build_exports_trie(&exported_globals)
    } else {
        vec![0u8; 8]
    };
    let symoff = exports_off + exports_trie.len();
    let n_extdef = if as_dylib { exported_globals.len() } else { 1 };
    let nsyms = n_extdef + imports.len();
    let mut strtab = vec![0u8];
    let mut ext_name_offs = Vec::with_capacity(n_extdef);
    if as_dylib {
        for (name, _) in &exported_globals {
            ext_name_offs.push(strtab.len() as u32);
            strtab.extend_from_slice(name.as_bytes());
            strtab.push(0);
        }
    } else {
        ext_name_offs.push(strtab.len() as u32);
        strtab.extend_from_slice(b"__mh_execute_header\0");
    }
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

    let n_code_slots = codesig_off.div_ceil(4096);
    let ident = if as_dylib {
        b"libmimoid.dylib\0".as_slice()
    } else {
        b"mimoid.out\0".as_slice()
    };
    let cd_header_len = 88usize;
    let hash_off = cd_header_len + ident.len();
    let cd_len = hash_off + n_code_slots * 32;
    let codesig_size = 12 + 8 + cd_len;
    let total_file_size = codesig_off + codesig_size;
    let linkedit_file_size = total_file_size - linkedit_off;
    let linkedit_vm_size = align_up(linkedit_file_size, PAGE_SIZE);

    let mut out = vec![0u8; total_file_size];
    write_u32_le(&mut out, 0, MH_MAGIC_64);
    write_u32_le(&mut out, 4, CPU_TYPE_ARM64);
    write_u32_le(&mut out, 8, CPU_SUBTYPE_ARM64_ALL);
    write_u32_le(&mut out, 12, if as_dylib { MH_DYLIB } else { MH_EXECUTE });
    write_u32_le(&mut out, 16, ncmds);
    write_u32_le(&mut out, 20, sizeofcmds);
    write_u32_le(
        &mut out,
        24,
        if as_dylib { 0x0010_0085 } else { 0x0020_0085 },
    );

    let mut lc = 32;
    if !as_dylib {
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
    }

    // __TEXT
    write_seg_cmd(
        &mut out,
        lc,
        text_seg_cmd_sz,
        b"__TEXT",
        vm_base,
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

    // __DATA_CONST (__got)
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
    write_u32_le(&mut out, lc + 68, 0x10);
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
    write_u32_le(&mut out, lc + 72 + 68, imports.len() as u32);
    lc += 72 + 80;

    // __DATA (__data)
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

    // __LINKEDIT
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

    // LC_DYLD_CHAINED_FIXUPS
    write_u32_le(&mut out, lc, LC_DYLD_CHAINED_FIXUPS);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, fixups_off as u32);
    write_u32_le(&mut out, lc + 12, fixups.len() as u32);
    lc += 16;

    // LC_DYLD_EXPORTS_TRIE
    write_u32_le(&mut out, lc, LC_DYLD_EXPORTS_TRIE);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, exports_off as u32);
    write_u32_le(
        &mut out,
        lc + 12,
        if as_dylib {
            exports_trie.len() as u32
        } else {
            0
        },
    );
    lc += 16;

    // LC_SYMTAB
    write_u32_le(&mut out, lc, LC_SYMTAB);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, symoff as u32);
    write_u32_le(&mut out, lc + 12, nsyms as u32);
    write_u32_le(&mut out, lc + 16, stroff as u32);
    write_u32_le(&mut out, lc + 20, strtab.len() as u32);
    lc += 24;

    // LC_DYSYMTAB
    write_u32_le(&mut out, lc, LC_DYSYMTAB);
    write_u32_le(&mut out, lc + 4, 80);
    write_u32_le(&mut out, lc + 16, 0); // iextdefsym = 0
    write_u32_le(&mut out, lc + 20, n_extdef as u32);
    write_u32_le(&mut out, lc + 24, n_extdef as u32); // iundefsym
    write_u32_le(&mut out, lc + 28, imports.len() as u32);
    write_u32_le(&mut out, lc + 56, indirectsymoff as u32);
    write_u32_le(&mut out, lc + 60, nindirectsyms as u32);
    lc += 80;

    if as_dylib {
        write_u32_le(&mut out, lc, LC_ID_DYLIB);
        write_u32_le(&mut out, lc + 4, id_dylib_sz);
        write_u32_le(&mut out, lc + 8, 24); // name offset
        write_u32_le(&mut out, lc + 12, 2);
        write_u32_le(&mut out, lc + 16, 0x0001_0000);
        write_u32_le(&mut out, lc + 20, 0x0001_0000);
        out[lc + 24..lc + 40].copy_from_slice(b"libmimoid.dylib\0");
        lc += id_dylib_sz as usize;

        // LC_UUID
        write_u32_le(&mut out, lc, LC_UUID);
        write_u32_le(&mut out, lc + 4, 24);
        let uuid_digest = sha256(&text);
        out[lc + 8..lc + 24].copy_from_slice(&uuid_digest[..16]);
        lc += 24;
    } else {
        write_u32_le(&mut out, lc, LC_LOAD_DYLINKER);
        write_u32_le(&mut out, lc + 4, 32);
        write_u32_le(&mut out, lc + 8, 12);
        out[lc + 12..lc + 26].copy_from_slice(b"/usr/lib/dyld\0");
        lc += 32;
    }

    // LC_BUILD_VERSION
    write_u32_le(&mut out, lc, LC_BUILD_VERSION);
    write_u32_le(&mut out, lc + 4, 24);
    write_u32_le(&mut out, lc + 8, 1);
    write_u32_le(&mut out, lc + 12, 0x000F_0000);
    write_u32_le(&mut out, lc + 16, 0x000F_0000);
    write_u32_le(&mut out, lc + 20, 0);
    lc += 24;

    if !as_dylib {
        let entryoff = (text_off + obj.entry_offset.unwrap_or(0)) as u64;
        write_u32_le(&mut out, lc, LC_MAIN);
        write_u32_le(&mut out, lc + 4, 24);
        write_u64_le(&mut out, lc + 8, entryoff);
        write_u64_le(&mut out, lc + 16, 0);
        lc += 24;
    }

    // LC_LOAD_DYLIB ("/usr/lib/libSystem.B.dylib")
    write_u32_le(&mut out, lc, LC_LOAD_DYLIB);
    write_u32_le(&mut out, lc + 4, 56);
    write_u32_le(&mut out, lc + 8, 24);
    write_u32_le(&mut out, lc + 12, 2);
    write_u32_le(&mut out, lc + 16, 0x054F_0000);
    write_u32_le(&mut out, lc + 20, 0x0001_0000);
    out[lc + 24..lc + 51].copy_from_slice(b"/usr/lib/libSystem.B.dylib\0");
    lc += 56;

    // LC_CODE_SIGNATURE
    write_u32_le(&mut out, lc, LC_CODE_SIGNATURE);
    write_u32_le(&mut out, lc + 4, 16);
    write_u32_le(&mut out, lc + 8, codesig_off as u32);
    write_u32_le(&mut out, lc + 12, codesig_size as u32);

    out[text_off..text_off + text.len()].copy_from_slice(&text);
    out[stubs_off..stubs_off + stubs.len()].copy_from_slice(&stubs);
    if has_rodata {
        out[rodata_off..rodata_off + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }

    for idx in 0..imports.len() {
        let next = if (idx + 1).is_multiple_of(GOT_SLOTS_PER_PAGE) || idx + 1 == imports.len() {
            0u64
        } else {
            2u64
        };
        let bind_val: u64 = (1u64 << 63) | (next << 51) | (idx as u64);
        write_u64_le(&mut out, data_const_off + idx * 8, bind_val);
    }

    out[fixups_off..fixups_off + fixups.len()].copy_from_slice(&fixups);
    out[exports_off..exports_off + exports_trie.len()].copy_from_slice(&exports_trie);
    if as_dylib {
        for (idx, ((_, img_off), &name_off)) in exported_globals
            .iter()
            .zip(ext_name_offs.iter())
            .enumerate()
        {
            let base = symoff + idx * 16;
            write_u32_le(&mut out, base, name_off);
            out[base + 4] = 0x0F;
            out[base + 5] = 1;
            write_u16_le(&mut out, base + 6, 0);
            write_u64_le(&mut out, base + 8, vm_base + *img_off);
        }
    } else {
        write_u32_le(&mut out, symoff, ext_name_offs[0]);
        out[symoff + 4] = 0x0F;
        out[symoff + 5] = 1;
        write_u16_le(&mut out, symoff + 6, 0x0010);
        write_u64_le(&mut out, symoff + 8, TEXT_VM_BASE);
    }
    for (idx, &name_off) in imp_name_offs.iter().enumerate() {
        let base = symoff + (n_extdef + idx) * 16;
        write_u32_le(&mut out, base, name_off);
        out[base + 4] = 0x01; // N_UNDF | N_EXT
        out[base + 5] = 0;
        write_u16_le(&mut out, base + 6, 0x0100);
        write_u64_le(&mut out, base + 8, 0);
    }
    for idx in 0..imports.len() {
        let sym_idx = (n_extdef + idx) as u32;
        write_u32_le(&mut out, indirectsymoff + idx * 4, sym_idx);
        write_u32_le(
            &mut out,
            indirectsymoff + (imports.len() + idx) * 4,
            sym_idx,
        );
    }
    out[stroff..stroff + strtab.len()].copy_from_slice(&strtab);

    let sig = build_adhoc_codesig(
        &out[..codesig_off],
        ident,
        text_seg_size as u64,
        u64::from(!as_dylib),
    );
    debug_assert_eq!(sig.len(), codesig_size);
    out[codesig_off..codesig_off + sig.len()].copy_from_slice(&sig);
    out
}

pub(super) fn build_exports_trie(syms: &[(&str, u64)]) -> Vec<u8> {
    #[derive(Default)]
    struct Node {
        export_off: Option<u64>,
        edges: Vec<(String, usize)>,
    }

    fn insert(nodes: &mut Vec<Node>, cur: usize, rest: &str, img_off: u64) {
        if rest.is_empty() {
            nodes[cur].export_off = Some(img_off);
            return;
        }
        let first = rest.as_bytes()[0];
        if let Some(pos) = nodes[cur]
            .edges
            .iter()
            .position(|(edge, _)| edge.as_bytes()[0] == first)
        {
            let existing = nodes[cur].edges[pos].0.clone();
            let child_idx = nodes[cur].edges[pos].1;
            let lcp = existing
                .as_bytes()
                .iter()
                .zip(rest.as_bytes().iter())
                .take_while(|(a, b)| a == b)
                .count();
            if lcp == existing.len() {
                insert(nodes, child_idx, &rest[lcp..], img_off);
            } else {
                let split = nodes.len();
                let suffix = existing[lcp..].to_owned();
                nodes.push(Node {
                    export_off: None,
                    edges: vec![(suffix, child_idx)],
                });
                nodes[cur].edges[pos].0 = existing[..lcp].to_owned();
                nodes[cur].edges[pos].1 = split;
                insert(nodes, split, &rest[lcp..], img_off);
            }
        } else {
            let new_child = nodes.len();
            nodes.push(Node {
                export_off: Some(img_off),
                edges: Vec::new(),
            });
            nodes[cur].edges.push((rest.to_owned(), new_child));
        }
    }

    fn push_uleb(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }

    let mut nodes = vec![Node::default()];
    for &(name, off) in syms {
        insert(&mut nodes, 0, name, off);
    }

    let mut offsets = vec![0u64; nodes.len()];
    let mut bytes = Vec::new();
    for _ in 0..8 {
        let prev = offsets.clone();
        bytes.clear();
        for (idx, n) in nodes.iter().enumerate() {
            offsets[idx] = bytes.len() as u64;
            if let Some(exp) = n.export_off {
                let mut term = Vec::new();
                push_uleb(0, &mut term); // EXPORT_SYMBOL_FLAGS_KIND_REGULAR
                push_uleb(exp, &mut term);
                push_uleb(term.len() as u64, &mut bytes);
                bytes.extend_from_slice(&term);
            } else {
                bytes.push(0);
            }
            bytes.push(n.edges.len() as u8);
            for (edge, child) in &n.edges {
                bytes.extend_from_slice(edge.as_bytes());
                bytes.push(0);
                push_uleb(prev[*child], &mut bytes);
            }
        }
        if offsets == prev {
            break;
        }
    }
    while bytes.len() < 8 || !bytes.len().is_multiple_of(8) {
        bytes.push(0);
    }
    bytes
}

fn build_chained_fixups(
    data_const_off: u64,
    data_const_seg_size: usize,
    imports: &[String],
    seg_count: usize,
    data_const_seg_idx: usize,
) -> Vec<u8> {
    // dyld_chained_fixups_header (28 bytes), aligned to 32 bytes for starts_in_image.
    let starts_offset = 32u32;
    let starts_header_len = 4 + seg_count * 4;
    let page_count = data_const_seg_size / PAGE_SIZE;
    let seg_info_len = align_up(22 + page_count * 2, 4);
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
    write_u32_le(&mut b, s, seg_count as u32);
    write_u32_le(
        &mut b,
        s + 4 + data_const_seg_idx * 4,
        starts_header_len as u32,
    );

    // dyld_chained_starts_in_segment for __DATA_CONST
    let seg = s + starts_header_len;
    write_u32_le(&mut b, seg, seg_info_len as u32);
    write_u16_le(&mut b, seg + 4, PAGE_SIZE as u16);
    write_u16_le(&mut b, seg + 6, 6); // DYLD_CHAINED_PTR_64_OFFSET
    write_u64_le(&mut b, seg + 8, data_const_off);
    write_u32_le(&mut b, seg + 16, 0); // max_valid_pointer
    write_u16_le(&mut b, seg + 20, page_count as u16); // page_count
    for p in 0..page_count {
        let page_start = if p * GOT_SLOTS_PER_PAGE < imports.len() {
            0u16
        } else {
            DYLD_CHAINED_PTR_START_NONE
        };
        write_u16_le(&mut b, seg + 22 + p * 2, page_start);
    }

    for (i, w) in import_words.iter().enumerate() {
        write_u32_le(&mut b, imports_offset as usize + i * 4, *w);
    }
    b[symbols_offset as usize..symbols_offset as usize + syms.len()].copy_from_slice(&syms);
    b
}

pub(super) fn build_adhoc_codesig(
    image: &[u8],
    ident: &[u8],
    exec_seg_limit: u64,
    exec_seg_flags: u64,
) -> Vec<u8> {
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
    b.extend_from_slice(&exec_seg_flags.to_be_bytes()); // execSegFlags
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
