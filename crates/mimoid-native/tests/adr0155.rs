use mimoid_native::macho::{emit_macho_dylib, emit_macho_exe};
use mimoid_native::{NativeObject, NativeSymbol};

const MH_MAGIC_64: u32 = 0xFEED_FACF;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;
const PAGE_SIZE: usize = 0x4000;
const GOT_SLOTS_PER_PAGE: usize = PAGE_SIZE / 8;
const DYLD_CHAINED_PTR_START_NONE: u16 = 0xFFFF;

#[derive(Debug, Clone)]
struct Section {
    sectname: String,
    segname: String,
    addr: u64,
    size: u64,
    offset: u32,
}

#[derive(Debug, Clone)]
struct Segment {
    segname: String,
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    sections: Vec<Section>,
}

struct ParsedMachO {
    segments: Vec<Segment>,
    fixups_off: u32,
    fixups_size: u32,
    codesig_off: u32,
    codesig_size: u32,
}

fn read_u16_le(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([bytes[off], bytes[off + 1]])
}

fn read_u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn read_u64_le(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
        bytes[off + 4],
        bytes[off + 5],
        bytes[off + 6],
        bytes[off + 7],
    ])
}

fn read_fixed16(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..end].to_vec()).expect("valid utf8 name")
}

fn align_up(v: usize, align: usize) -> usize {
    (v + align - 1) & !(align - 1)
}

fn parse_macho(bytes: &[u8]) -> ParsedMachO {
    assert_eq!(read_u32_le(bytes, 0), MH_MAGIC_64);
    let ncmds = read_u32_le(bytes, 16) as usize;
    let mut off = 32usize;
    let mut segments = Vec::new();
    let mut fixups_off = 0u32;
    let mut fixups_size = 0u32;
    let mut codesig_off = 0u32;
    let mut codesig_size = 0u32;

    for _ in 0..ncmds {
        let cmd = read_u32_le(bytes, off);
        let cmdsize = read_u32_le(bytes, off + 4) as usize;
        match cmd {
            LC_SEGMENT_64 => {
                let segname = read_fixed16(&bytes[off + 8..off + 24]);
                let vmaddr = read_u64_le(bytes, off + 24);
                let vmsize = read_u64_le(bytes, off + 32);
                let fileoff = read_u64_le(bytes, off + 40);
                let filesize = read_u64_le(bytes, off + 48);
                let nsects = read_u32_le(bytes, off + 64) as usize;
                let mut sections = Vec::with_capacity(nsects);
                for s_idx in 0..nsects {
                    let s = off + 72 + s_idx * 80;
                    sections.push(Section {
                        sectname: read_fixed16(&bytes[s..s + 16]),
                        segname: read_fixed16(&bytes[s + 16..s + 32]),
                        addr: read_u64_le(bytes, s + 32),
                        size: read_u64_le(bytes, s + 40),
                        offset: read_u32_le(bytes, s + 48),
                    });
                }
                segments.push(Segment {
                    segname,
                    vmaddr,
                    vmsize,
                    fileoff,
                    filesize,
                    sections,
                });
            }
            LC_DYLD_CHAINED_FIXUPS => {
                fixups_off = read_u32_le(bytes, off + 8);
                fixups_size = read_u32_le(bytes, off + 12);
            }
            LC_CODE_SIGNATURE => {
                codesig_off = read_u32_le(bytes, off + 8);
                codesig_size = read_u32_le(bytes, off + 12);
            }
            _ => {}
        }
        off += cmdsize;
    }

    ParsedMachO {
        segments,
        fixups_off,
        fixups_size,
        codesig_off,
        codesig_size,
    }
}

fn minimal_obj(data_size: usize, extern_imports: Vec<String>) -> NativeObject {
    // mov w0, #0; ret
    let text = vec![0x00, 0x00, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6];
    NativeObject {
        text,
        rodata: Vec::new(),
        data_size,
        symbols: vec![NativeSymbol {
            name: "_main".to_owned(),
            offset: 0,
            is_global: true,
        }],
        relocs: Vec::new(),
        extern_imports,
        entry_offset: Some(0),
    }
}

fn find_seg<'a>(parsed: &'a ParsedMachO, name: &str) -> &'a Segment {
    parsed
        .segments
        .iter()
        .find(|s| s.segname == name)
        .unwrap_or_else(|| panic!("missing segment {name}"))
}

fn assert_layout_i4(bin: &[u8], parsed: &ParsedMachO) {
    let text = find_seg(parsed, "__TEXT");
    let data_const = find_seg(parsed, "__DATA_CONST");
    let data = find_seg(parsed, "__DATA");
    let linkedit = find_seg(parsed, "__LINKEDIT");

    assert_eq!(data_const.fileoff, text.fileoff + text.filesize);
    assert_eq!(data.fileoff, data_const.fileoff + data_const.filesize);
    assert_eq!(linkedit.fileoff, data.fileoff + data.filesize);
    assert_eq!(linkedit.fileoff + linkedit.filesize, bin.len() as u64);
    assert_eq!(
        parsed.codesig_off as u64 + parsed.codesig_size as u64,
        bin.len() as u64
    );
    assert!(parsed.fixups_off as u64 >= linkedit.fileoff);
    assert!(
        parsed.fixups_off as u64 + parsed.fixups_size as u64
            <= linkedit.fileoff + linkedit.filesize
    );
}

fn assert_chained_fixups(bin: &[u8], parsed: &ParsedMachO, as_dylib: bool, import_count: usize) {
    let data_const = find_seg(parsed, "__DATA_CONST");
    let expected_page_count = data_const.filesize as usize / PAGE_SIZE;
    let dc_seg_idx = if as_dylib { 1 } else { 2 };
    let expected_seg_count = if as_dylib { 4 } else { 5 };

    let fix = parsed.fixups_off as usize;
    let starts_off = read_u32_le(bin, fix + 4) as usize;
    let starts = fix + starts_off;
    let seg_count = read_u32_le(bin, starts) as usize;
    assert_eq!(seg_count, expected_seg_count);

    let seg_info_rel = read_u32_le(bin, starts + 4 + dc_seg_idx * 4) as usize;
    let seg = starts + seg_info_rel;
    let seg_info_len = read_u32_le(bin, seg) as usize;
    assert_eq!(seg_info_len, align_up(22 + expected_page_count * 2, 4));
    assert_eq!(read_u16_le(bin, seg + 4) as usize, PAGE_SIZE);
    assert_eq!(read_u16_le(bin, seg + 6), 6); // DYLD_CHAINED_PTR_64_OFFSET
    assert_eq!(read_u64_le(bin, seg + 8), data_const.fileoff);

    let page_count = read_u16_le(bin, seg + 20) as usize;
    assert_eq!(page_count, expected_page_count);
    for p in 0..page_count {
        let expected_start = if p * GOT_SLOTS_PER_PAGE < import_count {
            0
        } else {
            DYLD_CHAINED_PTR_START_NONE
        };
        assert_eq!(
            read_u16_le(bin, seg + 22 + p * 2),
            expected_start,
            "page_start[{p}] mismatch (imports={import_count})"
        );
    }

    let got_off = data_const.fileoff as usize;
    for idx in 0..import_count {
        let entry = read_u64_le(bin, got_off + idx * 8);
        assert_eq!(entry >> 63, 1, "bind bit must be set at idx={idx}");
        let next = (entry >> 51) & 0xFFF;
        let expected_next =
            if (idx + 1).is_multiple_of(GOT_SLOTS_PER_PAGE) || idx + 1 == import_count {
                0
            } else {
                2
            };
        assert_eq!(
            next, expected_next,
            "GOT next mismatch at idx={idx} (imports={import_count})"
        );
        assert_eq!(
            entry & 0xFF_FFFF,
            idx as u64,
            "ordinal mismatch at idx={idx}"
        );
    }
}

#[test]
fn adr0155_i1_i4_macho_data_segment_dynamic_alignment() {
    let cases = [
        (0usize, PAGE_SIZE as u64),
        (16_384, PAGE_SIZE as u64),
        (16_385, (PAGE_SIZE * 2) as u64),
        (21_032, (PAGE_SIZE * 2) as u64),
    ];

    for (data_size, expected_data_seg) in cases {
        let obj = minimal_obj(data_size, Vec::new());
        for (as_dylib, bin) in [
            (false, emit_macho_exe(&obj)),
            (true, emit_macho_dylib(&obj)),
        ] {
            let parsed = parse_macho(&bin);
            let data = find_seg(&parsed, "__DATA");
            let data_const = find_seg(&parsed, "__DATA_CONST");

            assert_eq!(
                data.vmsize, expected_data_seg,
                "data_size={data_size}, as_dylib={as_dylib}"
            );
            assert_eq!(
                data.filesize, expected_data_seg,
                "data_size={data_size}, as_dylib={as_dylib}"
            );
            assert_eq!(data.vmsize % PAGE_SIZE as u64, 0);
            assert!(data.vmsize >= data_size.max(8) as u64);

            let data_sect = data
                .sections
                .iter()
                .find(|s| s.sectname == "__data" && s.segname == "__DATA")
                .expect("missing __data section");
            assert_eq!(data_sect.size, data_size.max(8) as u64);
            assert!(data_sect.addr + data_sect.size <= data.vmaddr + data.vmsize);
            assert!(data_sect.offset as u64 + data_sect.size <= data.fileoff + data.filesize);
            if data_size == PAGE_SIZE {
                assert_eq!(
                    data_sect.offset as u64 + data_sect.size,
                    data.fileoff + data.filesize
                );
            }

            assert_eq!(data_const.vmsize, PAGE_SIZE as u64);
            assert_eq!(data_const.filesize, PAGE_SIZE as u64);
            let got_sect = data_const
                .sections
                .iter()
                .find(|s| s.sectname == "__got" && s.segname == "__DATA_CONST")
                .expect("missing __got section");
            assert!(got_sect.addr + got_sect.size <= data_const.vmaddr + data_const.vmsize);
            assert!(
                got_sect.offset as u64 + got_sect.size <= data_const.fileoff + data_const.filesize
            );

            assert_layout_i4(&bin, &parsed);
            // Empty imports falls back to 3 default imports (_exit, _mmap, _write).
            assert_chained_fixups(&bin, &parsed, as_dylib, 3);
        }
    }
}

#[test]
fn adr0155_i2_i3_i4_macho_got_multipage_chained_fixups() {
    let cases = [
        (2_048usize, PAGE_SIZE as u64, 1usize),
        (2_049usize, (PAGE_SIZE * 2) as u64, 2usize),
    ];

    for (import_count, expected_dc_seg, expected_pages) in cases {
        let imports: Vec<String> = (0..import_count).map(|i| format!("_sym_{i}")).collect();
        let obj = minimal_obj(0, imports);
        for (as_dylib, bin) in [
            (false, emit_macho_exe(&obj)),
            (true, emit_macho_dylib(&obj)),
        ] {
            let parsed = parse_macho(&bin);
            let data_const = find_seg(&parsed, "__DATA_CONST");

            assert_eq!(
                data_const.vmsize, expected_dc_seg,
                "imports={import_count}, as_dylib={as_dylib}"
            );
            assert_eq!(
                data_const.filesize, expected_dc_seg,
                "imports={import_count}, as_dylib={as_dylib}"
            );
            assert_eq!(data_const.vmsize / PAGE_SIZE as u64, expected_pages as u64);

            let got_sect = data_const
                .sections
                .iter()
                .find(|s| s.sectname == "__got" && s.segname == "__DATA_CONST")
                .expect("missing __got section");
            assert_eq!(got_sect.size, (import_count * 8) as u64);
            assert!(got_sect.addr + got_sect.size <= data_const.vmaddr + data_const.vmsize);
            assert!(
                got_sect.offset as u64 + got_sect.size <= data_const.fileoff + data_const.filesize
            );

            assert_layout_i4(&bin, &parsed);
            assert_chained_fixups(&bin, &parsed, as_dylib, import_count);
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0155_a3_large_data_macho_executes_on_macos() {
    use mimoid_native::{NativeReloc, RelocKind, RelocTarget};
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::Command;

    // Touch the final 8-byte slot of the 21,032-byte __data section to verify RW mapping.
    // adrp x1, #0; add x1, x1, #0; str xzr, [x1]; mov w0, #0; ret
    let mut text = Vec::new();
    for insn in [
        0x9000_0001u32,
        0x9100_0021u32,
        0xF900_003Fu32,
        0x5280_0000u32,
        0xD65F_03C0u32,
    ] {
        text.extend_from_slice(&insn.to_le_bytes());
    }
    let obj = NativeObject {
        text,
        rodata: Vec::new(),
        data_size: 21_032,
        symbols: vec![NativeSymbol {
            name: "_main".to_owned(),
            offset: 0,
            is_global: true,
        }],
        relocs: vec![NativeReloc {
            offset: 0,
            kind: RelocKind::Aarch64AdrpAddPage21,
            target: RelocTarget::Data(21_024),
        }],
        extern_imports: Vec::new(),
        entry_offset: Some(0),
    };
    let bin = emit_macho_exe(&obj);

    let tmp = std::env::temp_dir().join(format!("mimoid_native_adr0155_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir");
    let exe = tmp.join("large_data_exe");
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true).mode(0o755);
    let mut file = open.open(&exe).expect("create exe");
    file.write_all(&bin).expect("write exe");
    file.sync_all().expect("sync exe");
    drop(file);

    let mut attempts = 0usize;
    let out = loop {
        match Command::new(&exe).output() {
            Ok(out) => break out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(err) => panic!("run exe: {err:?}"),
        }
    };
    let _ = fs::remove_dir_all(&tmp);
    assert_eq!(
        out.status.code(),
        Some(0),
        "expected exit code 0, got {:?}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}
