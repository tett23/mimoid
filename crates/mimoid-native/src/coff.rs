use super::{NativeObject, NativeOsKind, RelocKind, RelocTarget};
use mimoid_ir::sym::SymMap;

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_REL_AMD64_REL32: u16 = 0x0004;

const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
const IMAGE_SCN_ALIGN_16BYTES: u32 = 0x0050_0000;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

const IMAGE_SYM_CLASS_EXTERNAL: u8 = 2;
const IMAGE_SYM_CLASS_STATIC: u8 = 3;
const IMAGE_SYM_TYPE_FUNCTION: u16 = 0x20;

const COFF_HEADER_SIZE: usize = 20;
const SECTION_HEADER_SIZE: usize = 40;
const RELOC_SIZE: usize = 10;
const SYMBOL_SIZE: usize = 18;

struct CoffSymbol {
    name: String,
    value: u32,
    section_number: i16,
    sym_type: u16,
    storage_class: u8,
}

struct CoffReloc {
    virtual_address: u32,
    symbol_index: u32,
    reloc_type: u16,
}

/// Emits a COFF x86_64 relocatable object file (`.obj`) from a [`NativeObject`].
#[must_use]
pub fn emit_coff_obj(obj: &NativeObject, _os: NativeOsKind) -> Vec<u8> {
    let mut text = obj.text.clone();

    let mut sym_offsets: SymMap<usize> = SymMap::with_capacity(obj.symbols.len());
    for s in &obj.symbols {
        sym_offsets.insert(&s.name, s.offset);
    }

    // Section indices (1-based in COFF):
    // 1: .text
    // 2: .rdata
    // 3: .bss
    let mut syms: Vec<CoffSymbol> =
        Vec::with_capacity(3 + obj.symbols.len() + obj.extern_imports.len());
    syms.push(CoffSymbol {
        name: ".text".to_owned(),
        value: 0,
        section_number: 1,
        sym_type: 0,
        storage_class: IMAGE_SYM_CLASS_STATIC,
    });
    let rdata_sym_idx = syms.len() as u32;
    syms.push(CoffSymbol {
        name: ".rdata".to_owned(),
        value: 0,
        section_number: 2,
        sym_type: 0,
        storage_class: IMAGE_SYM_CLASS_STATIC,
    });
    let bss_sym_idx = syms.len() as u32;
    syms.push(CoffSymbol {
        name: ".bss".to_owned(),
        value: 0,
        section_number: 3,
        sym_type: 0,
        storage_class: IMAGE_SYM_CLASS_STATIC,
    });

    let mut sym_idx_map: SymMap<u32> =
        SymMap::with_capacity(obj.symbols.len() + obj.extern_imports.len());

    for s in obj.symbols.iter().filter(|s| !s.is_global) {
        let idx = syms.len() as u32;
        sym_idx_map.insert(&s.name, idx);
        syms.push(CoffSymbol {
            name: s.name.clone(),
            value: s.offset as u32,
            section_number: 1,
            sym_type: IMAGE_SYM_TYPE_FUNCTION,
            storage_class: IMAGE_SYM_CLASS_STATIC,
        });
    }
    for s in obj.symbols.iter().filter(|s| s.is_global) {
        let idx = syms.len() as u32;
        sym_idx_map.insert(&s.name, idx);
        syms.push(CoffSymbol {
            name: s.name.clone(),
            value: s.offset as u32,
            section_number: 1,
            sym_type: IMAGE_SYM_TYPE_FUNCTION,
            storage_class: IMAGE_SYM_CLASS_EXTERNAL,
        });
    }
    for imp in &obj.extern_imports {
        if sym_idx_map.get(imp).is_none() {
            let idx = syms.len() as u32;
            sym_idx_map.insert(imp, idx);
            syms.push(CoffSymbol {
                name: imp.clone(),
                value: 0,
                section_number: 0,
                sym_type: IMAGE_SYM_TYPE_FUNCTION,
                storage_class: IMAGE_SYM_CLASS_EXTERNAL,
            });
        }
    }

    let mut relocs: Vec<CoffReloc> = Vec::new();
    for r in &obj.relocs {
        match r.kind {
            RelocKind::X86CallRel32 | RelocKind::X86JmpRel32 => {
                if let RelocTarget::Func(name) = &r.target {
                    if let Some(&target_off) = sym_offsets.get(name) {
                        let rel = target_off as isize - (r.offset as isize + 4);
                        text[r.offset..r.offset + 4].copy_from_slice(&(rel as i32).to_le_bytes());
                    } else {
                        let sidx = if let Some(&idx) = sym_idx_map.get(name) {
                            idx
                        } else {
                            let idx = syms.len() as u32;
                            sym_idx_map.insert(name, idx);
                            syms.push(CoffSymbol {
                                name: name.clone(),
                                value: 0,
                                section_number: 0,
                                sym_type: IMAGE_SYM_TYPE_FUNCTION,
                                storage_class: IMAGE_SYM_CLASS_EXTERNAL,
                            });
                            idx
                        };
                        text[r.offset..r.offset + 4].copy_from_slice(&0i32.to_le_bytes());
                        relocs.push(CoffReloc {
                            virtual_address: r.offset as u32,
                            symbol_index: sidx,
                            reloc_type: IMAGE_REL_AMD64_REL32,
                        });
                    }
                }
            }
            RelocKind::X86LeaRipRel32 | RelocKind::X86CmpRipRel32 => {
                let (reloc_type, adj) = if r.kind == RelocKind::X86CmpRipRel32 {
                    (5u16, 5isize) // IMAGE_REL_AMD64_REL32_1
                } else {
                    (IMAGE_REL_AMD64_REL32, 4isize)
                };
                match &r.target {
                    RelocTarget::Rodata(off) => {
                        text[r.offset..r.offset + 4].copy_from_slice(&(*off as i32).to_le_bytes());
                        relocs.push(CoffReloc {
                            virtual_address: r.offset as u32,
                            symbol_index: rdata_sym_idx,
                            reloc_type,
                        });
                    }
                    RelocTarget::Data(off) => {
                        text[r.offset..r.offset + 4].copy_from_slice(&(*off as i32).to_le_bytes());
                        relocs.push(CoffReloc {
                            virtual_address: r.offset as u32,
                            symbol_index: bss_sym_idx,
                            reloc_type,
                        });
                    }
                    RelocTarget::Func(name) => {
                        if let Some(&target_off) = sym_offsets.get(name) {
                            let rel = target_off as isize - (r.offset as isize + adj);
                            text[r.offset..r.offset + 4]
                                .copy_from_slice(&(rel as i32).to_le_bytes());
                        } else if let Some(&sidx) = sym_idx_map.get(name) {
                            text[r.offset..r.offset + 4].copy_from_slice(&0i32.to_le_bytes());
                            relocs.push(CoffReloc {
                                virtual_address: r.offset as u32,
                                symbol_index: sidx,
                                reloc_type,
                            });
                        }
                    }
                }
            }
            RelocKind::Aarch64Call26
            | RelocKind::Aarch64Jump26
            | RelocKind::Aarch64AdrpAddPage21
            | RelocKind::Aarch64AdrpLdrPage21 => {}
        }
    }

    let num_sections: u16 = 3;
    let hdrs_end = COFF_HEADER_SIZE + usize::from(num_sections) * SECTION_HEADER_SIZE;

    let text_raw_ptr = if text.is_empty() {
        0
    } else {
        align_up(hdrs_end, 16)
    };
    let after_text = if text.is_empty() {
        hdrs_end
    } else {
        text_raw_ptr + text.len()
    };

    let rdata_raw_ptr = if obj.rodata.is_empty() {
        0
    } else {
        align_up(after_text, 16)
    };
    let after_rdata = if obj.rodata.is_empty() {
        after_text
    } else {
        rdata_raw_ptr + obj.rodata.len()
    };

    let text_reloc_ptr = if relocs.is_empty() {
        0
    } else {
        align_up(after_rdata, 4)
    };
    let after_relocs = if relocs.is_empty() {
        after_rdata
    } else {
        text_reloc_ptr + relocs.len() * RELOC_SIZE
    };

    let symtab_ptr = align_up(after_relocs, 4);
    let symtab_bytes = syms.len() * SYMBOL_SIZE;

    let mut strtab = vec![0u8; 4];
    let mut encoded_syms = Vec::with_capacity(symtab_bytes);
    for sym in &syms {
        let mut name_buf = [0u8; 8];
        if sym.name.len() <= 8 {
            name_buf[..sym.name.len()].copy_from_slice(sym.name.as_bytes());
        } else {
            let off = strtab.len() as u32;
            strtab.extend_from_slice(sym.name.as_bytes());
            strtab.push(0);
            name_buf[0..4].copy_from_slice(&0u32.to_le_bytes());
            name_buf[4..8].copy_from_slice(&off.to_le_bytes());
        }
        encoded_syms.extend_from_slice(&name_buf);
        encoded_syms.extend_from_slice(&sym.value.to_le_bytes());
        encoded_syms.extend_from_slice(&sym.section_number.to_le_bytes());
        encoded_syms.extend_from_slice(&sym.sym_type.to_le_bytes());
        encoded_syms.push(sym.storage_class);
        encoded_syms.push(0); // NumberOfAuxSymbols
    }
    let strtab_len = strtab.len() as u32;
    strtab[0..4].copy_from_slice(&strtab_len.to_le_bytes());

    let total_size = symtab_ptr + encoded_syms.len() + strtab.len();
    let mut out = vec![0u8; total_size];

    // COFF File Header (20 bytes)
    out[0..2].copy_from_slice(&IMAGE_FILE_MACHINE_AMD64.to_le_bytes());
    out[2..4].copy_from_slice(&num_sections.to_le_bytes());
    // TimeDateStamp = 0 (bytes 4..8)
    out[8..12].copy_from_slice(&(symtab_ptr as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(syms.len() as u32).to_le_bytes());
    // SizeOfOptionalHeader = 0 (bytes 16..18), Characteristics = 0 (bytes 18..20)

    // Section 1: .text
    write_section_header(
        &mut out[COFF_HEADER_SIZE..],
        b".text\0\0\0",
        text.len() as u32,
        text_raw_ptr as u32,
        text_reloc_ptr as u32,
        relocs.len() as u16,
        IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ | IMAGE_SCN_ALIGN_16BYTES,
    );

    // Section 2: .rdata
    write_section_header(
        &mut out[COFF_HEADER_SIZE + SECTION_HEADER_SIZE..],
        b".rdata\0\0",
        obj.rodata.len() as u32,
        rdata_raw_ptr as u32,
        0,
        0,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_ALIGN_16BYTES,
    );

    // Section 3: .bss
    write_section_header(
        &mut out[COFF_HEADER_SIZE + 2 * SECTION_HEADER_SIZE..],
        b".bss\0\0\0\0",
        obj.data_size.max(8) as u32,
        0,
        0,
        0,
        IMAGE_SCN_CNT_UNINITIALIZED_DATA
            | IMAGE_SCN_MEM_READ
            | IMAGE_SCN_MEM_WRITE
            | IMAGE_SCN_ALIGN_16BYTES,
    );

    if !text.is_empty() {
        out[text_raw_ptr..text_raw_ptr + text.len()].copy_from_slice(&text);
    }
    if !obj.rodata.is_empty() {
        out[rdata_raw_ptr..rdata_raw_ptr + obj.rodata.len()].copy_from_slice(&obj.rodata);
    }
    for (i, rel) in relocs.iter().enumerate() {
        let base = text_reloc_ptr + i * RELOC_SIZE;
        out[base..base + 4].copy_from_slice(&rel.virtual_address.to_le_bytes());
        out[base + 4..base + 8].copy_from_slice(&rel.symbol_index.to_le_bytes());
        out[base + 8..base + 10].copy_from_slice(&rel.reloc_type.to_le_bytes());
    }
    out[symtab_ptr..symtab_ptr + encoded_syms.len()].copy_from_slice(&encoded_syms);
    out[symtab_ptr + encoded_syms.len()..].copy_from_slice(&strtab);

    out
}

fn write_section_header(
    dst: &mut [u8],
    name: &[u8; 8],
    size_of_raw_data: u32,
    pointer_to_raw_data: u32,
    pointer_to_relocations: u32,
    number_of_relocations: u16,
    characteristics: u32,
) {
    dst[0..8].copy_from_slice(name);
    // VirtualSize = 0 (8..12), VirtualAddress = 0 (12..16)
    dst[16..20].copy_from_slice(&size_of_raw_data.to_le_bytes());
    dst[20..24].copy_from_slice(&pointer_to_raw_data.to_le_bytes());
    dst[24..28].copy_from_slice(&pointer_to_relocations.to_le_bytes());
    // PointerToLinenumbers = 0 (28..32)
    dst[32..34].copy_from_slice(&number_of_relocations.to_le_bytes());
    // NumberOfLinenumbers = 0 (34..36)
    dst[36..40].copy_from_slice(&characteristics.to_le_bytes());
}

const fn align_up(v: usize, align: usize) -> usize {
    (v + align - 1) & !(align - 1)
}
