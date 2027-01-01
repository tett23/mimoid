use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::{NativeObject, RelocKind, RelocTarget};
use super::{LinkConfig, LinkError, LinkInput, LinkRelocKind, LinkTargetFormat};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolBinding {
    Local,
    Global,
    Weak,
}

#[derive(Debug, Clone)]
pub struct ParsedSymbol {
    pub name: String,
    pub binding: SymbolBinding,
    pub section_index: Option<usize>, // index into ParsedObject.sections
    pub offset: u64,
    pub size: u64,
    pub is_common: bool,
    pub is_abs: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedReloc {
    pub offset: u64,
    pub kind: LinkRelocKind,
    pub sym_index: usize,                    // index into ParsedObject.symbols
    pub target_section_index: Option<usize>, // used when Mach-O r_extern == 0
    pub addend: i64,
}

#[derive(Debug, Clone)]
pub struct ParsedSection {
    pub name: String,
    pub segment: String,
    pub align: u64,
    pub flags: u64,
    pub data: Vec<u8>,
    pub is_alloc: bool,
    pub is_exec: bool,
    pub is_write: bool,
    pub is_nobits: bool,
    pub keep: bool,
    pub relocs: Vec<ParsedReloc>,
}

#[derive(Debug, Clone)]
pub struct ParsedObject {
    pub name: String,
    pub sections: Vec<ParsedSection>,
    pub symbols: Vec<ParsedSymbol>,
}

#[derive(Debug, Clone)]
pub struct ParsedArchive {
    pub name: String,
    pub members: Vec<ParsedObject>,
}

#[derive(Debug, Clone)]
pub struct ParsedSharedLib {
    pub install_name: String,
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum ParsedUnit {
    Object(ParsedObject),
    Archive(ParsedArchive),
    SharedLib(ParsedSharedLib),
}

pub fn parse_inputs(
    inputs: &[LinkInput],
    config: &LinkConfig,
) -> Result<Vec<ParsedUnit>, LinkError> {
    let mut units = Vec::with_capacity(inputs.len() + config.libraries.len());
    for (idx, input) in inputs.iter().enumerate() {
        match input {
            LinkInput::InMemory(obj) => {
                units.push(ParsedUnit::Object(parse_native_object(
                    &format!("<in-memory-{idx}>"),
                    obj,
                    config.format,
                )));
            }
            LinkInput::Bytes { name, data } => {
                units.push(parse_bytes_unit(name, data, config.format)?);
            }
        }
    }

    for lib in &config.libraries {
        if let Some(unit) = resolve_library(lib, config)? {
            units.push(unit);
        }
    }

    Ok(units)
}

fn resolve_library(name: &str, config: &LinkConfig) -> Result<Option<ParsedUnit>, LinkError> {
    let mut search_dirs: Vec<PathBuf> = config.library_paths.iter().map(PathBuf::from).collect();

    if config.format == LinkTargetFormat::MachoArm64 {
        if let Some(root) = &config.syslibroot {
            search_dirs.push(PathBuf::from(root).join("usr/lib"));
        }
        search_dirs.push(PathBuf::from(
            "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib",
        ));
        search_dirs.push(PathBuf::from(
            "/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk/usr/lib",
        ));
    } else {
        if let Some(root) = &config.syslibroot {
            search_dirs.push(PathBuf::from(root).join("usr/lib"));
            search_dirs.push(PathBuf::from(root).join("lib"));
        }
    }

    let candidates: Vec<String> = match config.format {
        LinkTargetFormat::MachoArm64 => vec![
            format!("lib{name}.dylib"),
            format!("lib{name}.tbd"),
            format!("lib{name}.a"),
        ],
        LinkTargetFormat::Elf64Aarch64 | LinkTargetFormat::Elf64X86_64 => {
            vec![format!("lib{name}.so"), format!("lib{name}.a")]
        }
    };

    for dir in &search_dirs {
        for cand in &candidates {
            let path = dir.join(cand);
            if path.is_file() {
                let data = fs::read(&path).map_err(|e| {
                    LinkError::new(format!("failed to read '{}': {e}", path.display()))
                })?;
                return parse_bytes_unit(&path.to_string_lossy(), &data, config.format).map(Some);
            }
        }
    }

    // Built-in fallback stubs for standard system libraries when cross-linking without a sysroot.
    if config.format == LinkTargetFormat::MachoArm64 && name == "System" {
        return Ok(Some(ParsedUnit::SharedLib(ParsedSharedLib {
            install_name: "/usr/lib/libSystem.B.dylib".to_owned(),
            symbols: builtin_darwin_system_symbols(),
        })));
    }
    if matches!(
        config.format,
        LinkTargetFormat::Elf64Aarch64 | LinkTargetFormat::Elf64X86_64
    ) && name == "c"
    {
        return Ok(Some(ParsedUnit::SharedLib(ParsedSharedLib {
            install_name: "libc.so.6".to_owned(),
            symbols: builtin_linux_libc_symbols(),
        })));
    }

    Err(LinkError::new(format!("library not found: -l{name}")))
}

fn builtin_darwin_system_symbols() -> Vec<String> {
    [
        "_puts",
        "_printf",
        "_fprintf",
        "_sprintf",
        "_snprintf",
        "_write",
        "_read",
        "_open",
        "_close",
        "_exit",
        "__exit",
        "_abort",
        "_malloc",
        "_calloc",
        "_realloc",
        "_free",
        "_memcpy",
        "_memmove",
        "_memset",
        "_memcmp",
        "_strlen",
        "_strcmp",
        "_strncmp",
        "_strerror",
        "_getenv",
        "_clock_gettime",
        "___stderrp",
        "___stdoutp",
        "___stdinp",
        "___error",
        "dyld_stub_binder",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn builtin_linux_libc_symbols() -> Vec<String> {
    [
        "puts",
        "printf",
        "fprintf",
        "sprintf",
        "snprintf",
        "write",
        "read",
        "open",
        "close",
        "exit",
        "_exit",
        "abort",
        "malloc",
        "calloc",
        "realloc",
        "free",
        "memcpy",
        "memmove",
        "memset",
        "memcmp",
        "strlen",
        "strcmp",
        "strncmp",
        "__libc_start_main",
        "__errno_location",
        "stderr",
        "stdout",
        "stdin",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub fn parse_bytes_unit(
    name: &str,
    data: &[u8],
    format: LinkTargetFormat,
) -> Result<ParsedUnit, LinkError> {
    if data.starts_with(b"!<arch>\n") {
        return parse_ar_archive(name, data, format).map(ParsedUnit::Archive);
    }
    if data.starts_with(b"\x7fELF") {
        return parse_elf_unit(name, data, format);
    }
    if data.len() >= 4 {
        let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        if magic == 0xFEED_FACF {
            return parse_macho_unit(name, data, format);
        }
        let magic_be = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        if magic_be == 0xCAFE_BABE {
            let sliced = slice_fat_macho_arm64(name, data)?;
            return parse_macho_unit(name, sliced, format);
        }
    }
    if data.starts_with(b"--- !tapi-tbd") || data.starts_with(b"---") {
        return parse_tbd_stub(name, data).map(ParsedUnit::SharedLib);
    }

    Err(LinkError::new(format!(
        "unrecognized object/library format for '{name}'"
    )))
}

fn slice_fat_macho_arm64<'a>(name: &str, data: &'a [u8]) -> Result<&'a [u8], LinkError> {
    if data.len() < 8 {
        return Err(LinkError::new(format!("truncated fat Mach-O '{name}'")));
    }
    let nfat = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let mut off = 8;
    for _ in 0..nfat {
        if off + 20 > data.len() {
            break;
        }
        let cputype = u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
        let slice_off =
            u32::from_be_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]])
                as usize;
        let slice_size = u32::from_be_bytes([
            data[off + 12],
            data[off + 13],
            data[off + 14],
            data[off + 15],
        ]) as usize;
        if cputype == 0x0100_000C && slice_off + slice_size <= data.len() {
            return Ok(&data[slice_off..slice_off + slice_size]);
        }
        off += 20;
    }
    Err(LinkError::new(format!(
        "fat Mach-O '{name}' does not contain arm64 slice"
    )))
}

/// Converts an in-memory `NativeObject` into a `ParsedObject` with symbol-bounded subsections.
pub fn parse_native_object(
    name: &str,
    obj: &NativeObject,
    format: LinkTargetFormat,
) -> ParsedObject {
    let mut sections = Vec::new();
    let mut symbols = Vec::new();
    let mut sym_name_to_idx: Vec<(String, usize)> = Vec::new();

    // Split `obj.text` by symbol offsets so GC and ICF operate per-function.
    let mut split_points: Vec<usize> = obj.symbols.iter().map(|s| s.offset).collect();
    split_points.push(0);
    split_points.push(obj.text.len());
    split_points.sort_unstable();
    split_points.dedup();

    let mut range_to_sec: Vec<(usize, usize, usize)> = Vec::new();
    for win in split_points.windows(2) {
        let start = win[0];
        let end = win[1];
        if start == end && !obj.text.is_empty() {
            continue;
        }
        let sec_idx = sections.len();
        let (sec_name, seg_name) = match format {
            LinkTargetFormat::MachoArm64 => ("__text".to_owned(), "__TEXT".to_owned()),
            _ => (".text".to_owned(), String::new()),
        };
        sections.push(ParsedSection {
            name: sec_name,
            segment: seg_name,
            align: 4,
            flags: 0x6, // SHF_ALLOC | SHF_EXECINSTR
            data: obj.text[start..end].to_vec(),
            is_alloc: true,
            is_exec: true,
            is_write: false,
            is_nobits: false,
            keep: false,
            relocs: Vec::new(),
        });
        range_to_sec.push((start, end, sec_idx));
    }

    let mut rodata_sec_idx = None;
    if !obj.rodata.is_empty() {
        let idx = sections.len();
        let (sec_name, seg_name) = match format {
            LinkTargetFormat::MachoArm64 => ("__const".to_owned(), "__TEXT".to_owned()),
            _ => (".rodata".to_owned(), String::new()),
        };
        sections.push(ParsedSection {
            name: sec_name,
            segment: seg_name,
            align: 8,
            flags: 0x2, // SHF_ALLOC
            data: obj.rodata.clone(),
            is_alloc: true,
            is_exec: false,
            is_write: false,
            is_nobits: false,
            keep: false,
            relocs: Vec::new(),
        });
        rodata_sec_idx = Some(idx);
    }

    let mut data_sec_idx = None;
    if obj.data_size > 0 {
        let idx = sections.len();
        let (sec_name, seg_name) = match format {
            LinkTargetFormat::MachoArm64 => ("__bss".to_owned(), "__DATA".to_owned()),
            _ => (".bss".to_owned(), String::new()),
        };
        sections.push(ParsedSection {
            name: sec_name,
            segment: seg_name,
            align: 8,
            flags: 0x3, // SHF_ALLOC | SHF_WRITE
            data: vec![0u8; obj.data_size],
            is_alloc: true,
            is_exec: false,
            is_write: true,
            is_nobits: true,
            keep: false,
            relocs: Vec::new(),
        });
        data_sec_idx = Some(idx);
    }

    for s in &obj.symbols {
        let sec_idx = range_to_sec
            .iter()
            .find(|(st, en, _)| {
                s.offset >= *st && (s.offset < *en || (*st == *en && s.offset == *st))
            })
            .map(|(_, _, idx)| *idx)
            .unwrap_or(0);
        let local_off = range_to_sec
            .iter()
            .find(|(_, _, idx)| *idx == sec_idx)
            .map(|(st, _, _)| (s.offset - *st) as u64)
            .unwrap_or(0);
        let sym_idx = symbols.len();
        symbols.push(ParsedSymbol {
            name: s.name.clone(),
            binding: if s.is_global {
                SymbolBinding::Global
            } else {
                SymbolBinding::Local
            },
            section_index: Some(sec_idx),
            offset: local_off,
            size: 0,
            is_common: false,
            is_abs: false,
        });
        sym_name_to_idx.push((s.name.clone(), sym_idx));
    }

    // Pseudo-symbols for rodata and data
    let rodata_sym_idx = rodata_sec_idx.map(|sec_idx| {
        let idx = symbols.len();
        symbols.push(ParsedSymbol {
            name: format!("__mimoid_rodata_{name}"),
            binding: SymbolBinding::Local,
            section_index: Some(sec_idx),
            offset: 0,
            size: obj.rodata.len() as u64,
            is_common: false,
            is_abs: false,
        });
        idx
    });
    let data_sym_idx = data_sec_idx.map(|sec_idx| {
        let idx = symbols.len();
        symbols.push(ParsedSymbol {
            name: format!("__mimoid_data_{name}"),
            binding: SymbolBinding::Local,
            section_index: Some(sec_idx),
            offset: 0,
            size: obj.data_size as u64,
            is_common: false,
            is_abs: false,
        });
        idx
    });

    for imp in &obj.extern_imports {
        if !sym_name_to_idx.iter().any(|(n, _)| n == imp) {
            let idx = symbols.len();
            symbols.push(ParsedSymbol {
                name: imp.clone(),
                binding: SymbolBinding::Global,
                section_index: None,
                offset: 0,
                size: 0,
                is_common: false,
                is_abs: false,
            });
            sym_name_to_idx.push((imp.clone(), idx));
        }
    }

    let mut find_or_insert_sym = |target: &RelocTarget| -> (usize, i64) {
        match target {
            RelocTarget::Rodata(off) => (rodata_sym_idx.unwrap_or(0), *off as i64),
            RelocTarget::Data(off) => (data_sym_idx.unwrap_or(0), *off as i64),
            RelocTarget::Func(fname) => {
                if let Some((_, idx)) = sym_name_to_idx.iter().find(|(n, _)| n == fname) {
                    (*idx, 0)
                } else {
                    let idx = symbols.len();
                    symbols.push(ParsedSymbol {
                        name: fname.clone(),
                        binding: SymbolBinding::Global,
                        section_index: None,
                        offset: 0,
                        size: 0,
                        is_common: false,
                        is_abs: false,
                    });
                    sym_name_to_idx.push((fname.clone(), idx));
                    (idx, 0)
                }
            }
        }
    };

    for r in &obj.relocs {
        let Some((sec_start, _, sec_idx)) = range_to_sec
            .iter()
            .find(|(st, en, _)| r.offset >= *st && r.offset < *en)
            .copied()
        else {
            continue;
        };
        let local_off = (r.offset - sec_start) as u64;
        let (sym_index, addend) = find_or_insert_sym(&r.target);
        match r.kind {
            RelocKind::Aarch64Call26 => {
                let kind = if format == LinkTargetFormat::MachoArm64 {
                    LinkRelocKind::MachoArm64Branch26
                } else {
                    LinkRelocKind::Aarch64Call26
                };
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind,
                    sym_index,
                    target_section_index: None,
                    addend,
                });
            }
            RelocKind::Aarch64Jump26 => {
                let kind = if format == LinkTargetFormat::MachoArm64 {
                    LinkRelocKind::MachoArm64Branch26
                } else {
                    LinkRelocKind::Aarch64Jump26
                };
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind,
                    sym_index,
                    target_section_index: None,
                    addend,
                });
            }
            RelocKind::Aarch64AdrpAddPage21 | RelocKind::Aarch64AdrpLdrPage21 => {
                let (k1, k2) = if format == LinkTargetFormat::MachoArm64 {
                    (
                        LinkRelocKind::MachoArm64Page21,
                        LinkRelocKind::MachoArm64Pageoff12,
                    )
                } else {
                    (
                        LinkRelocKind::Aarch64AdrPrelPgHi21,
                        if r.kind == RelocKind::Aarch64AdrpLdrPage21 {
                            LinkRelocKind::Aarch64Ldst64AbsLo12Nc
                        } else {
                            LinkRelocKind::Aarch64AddAbsLo12Nc
                        },
                    )
                };
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind: k1,
                    sym_index,
                    target_section_index: None,
                    addend,
                });
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off + 4,
                    kind: k2,
                    sym_index,
                    target_section_index: None,
                    addend,
                });
            }
            RelocKind::X86CallRel32 | RelocKind::X86JmpRel32 => {
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind: LinkRelocKind::X86Plt32,
                    sym_index,
                    target_section_index: None,
                    addend: addend - 4,
                });
            }
            RelocKind::X86LeaRipRel32 => {
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind: LinkRelocKind::X86Pc32,
                    sym_index,
                    target_section_index: None,
                    addend: addend - 4,
                });
            }
            RelocKind::X86CmpRipRel32 => {
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind: LinkRelocKind::X86Pc32,
                    sym_index,
                    target_section_index: None,
                    addend: addend - 5,
                });
            }
        }
    }

    ParsedObject {
        name: name.to_owned(),
        sections,
        symbols,
    }
}

fn parse_ar_archive(
    name: &str,
    data: &[u8],
    format: LinkTargetFormat,
) -> Result<ParsedArchive, LinkError> {
    let mut pos = 8; // skip "!<arch>\n"
    let mut longnames: Option<&[u8]> = None;
    let mut members = Vec::new();

    while pos + 60 <= data.len() {
        let hdr = &data[pos..pos + 60];
        if &hdr[58..60] != b"`\n" {
            return Err(LinkError::new(format!(
                "corrupt ar member header in '{name}' at offset {pos}"
            )));
        }
        let raw_name = std::str::from_utf8(&hdr[0..16])
            .unwrap_or("")
            .trim_end_matches(' ');
        let size_str = std::str::from_utf8(&hdr[48..58]).unwrap_or("").trim();
        let member_size: usize = size_str.parse().map_err(|_| {
            LinkError::new(format!("invalid ar member size '{size_str}' in '{name}'"))
        })?;
        pos += 60;
        if pos + member_size > data.len() {
            return Err(LinkError::new(format!("truncated ar member in '{name}'")));
        }
        let payload = &data[pos..pos + member_size];
        pos += member_size;
        if member_size % 2 == 1 && pos < data.len() {
            pos += 1;
        }

        let (member_name, body) = if let Some(len_str) = raw_name.strip_prefix("#1/") {
            let name_len: usize = len_str.trim().parse().unwrap_or(0);
            if name_len > payload.len() {
                continue;
            }
            let n = std::str::from_utf8(&payload[..name_len])
                .unwrap_or("")
                .trim_end_matches('\0')
                .to_owned();
            (n, &payload[name_len..])
        } else if raw_name == "//" {
            longnames = Some(payload);
            continue;
        } else if let Some(off_str) = raw_name.strip_prefix('/') {
            if off_str.is_empty() || off_str == "SYM64/" {
                // GNU symbol table
                continue;
            }
            let off: usize = off_str.trim().parse().unwrap_or(usize::MAX);
            let n = if let Some(ln) = longnames {
                if off < ln.len() {
                    let end = ln[off..]
                        .iter()
                        .position(|&b| b == b'/' || b == b'\n' || b == 0)
                        .map(|p| off + p)
                        .unwrap_or(ln.len());
                    String::from_utf8_lossy(&ln[off..end]).into_owned()
                } else {
                    raw_name.to_owned()
                }
            } else {
                raw_name.to_owned()
            };
            (n, payload)
        } else {
            (raw_name.trim_end_matches('/').to_owned(), payload)
        };

        if member_name == "__.SYMDEF" || member_name == "__.SYMDEF SORTED" {
            continue;
        }
        if body.is_empty() {
            continue;
        }

        let full_name = format!("{name}({member_name})");
        if let ParsedUnit::Object(obj) = parse_bytes_unit(&full_name, body, format)? {
            members.push(obj);
        }
    }

    Ok(ParsedArchive {
        name: name.to_owned(),
        members,
    })
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, LinkError> {
    data.get(off..off + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| LinkError::new("unexpected EOF reading u16"))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, LinkError> {
    data.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| LinkError::new("unexpected EOF reading u32"))
}

fn read_u64(data: &[u8], off: usize) -> Result<u64, LinkError> {
    data.get(off..off + 8)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or_else(|| LinkError::new("unexpected EOF reading u64"))
}

fn read_i64(data: &[u8], off: usize) -> Result<i64, LinkError> {
    data.get(off..off + 8)
        .and_then(|s| s.try_into().ok())
        .map(i64::from_le_bytes)
        .ok_or_else(|| LinkError::new("unexpected EOF reading i64"))
}

fn read_cstr(strtab: &[u8], off: usize) -> String {
    if off >= strtab.len() {
        return String::new();
    }
    let end = strtab[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| off + p)
        .unwrap_or(strtab.len());
    String::from_utf8_lossy(&strtab[off..end]).into_owned()
}

fn parse_elf_unit(
    name: &str,
    data: &[u8],
    format: LinkTargetFormat,
) -> Result<ParsedUnit, LinkError> {
    if data.len() < 64 || data[4] != 2 || data[5] != 1 {
        return Err(LinkError::new(format!(
            "unsupported ELF class/endian in '{name}'"
        )));
    }
    let e_type = read_u16(data, 16)?;
    let e_machine = read_u16(data, 18)?;
    let expected_machine = match format {
        LinkTargetFormat::Elf64Aarch64 => 183,
        LinkTargetFormat::Elf64X86_64 => 62,
        LinkTargetFormat::MachoArm64 => {
            return Err(LinkError::new(format!(
                "cannot link ELF '{name}' into Mach-O"
            )));
        }
    };
    if e_machine != expected_machine {
        return Err(LinkError::new(format!(
            "ELF machine mismatch in '{name}': got {e_machine}, expected {expected_machine}"
        )));
    }

    let shoff = read_u64(data, 40)? as usize;
    let shentsize = read_u16(data, 58)? as usize;
    let shnum = read_u16(data, 60)? as usize;
    let shstrndx = read_u16(data, 62)? as usize;
    if shnum == 0 || shoff + shnum * shentsize > data.len() {
        return Err(LinkError::new(format!(
            "invalid ELF section table in '{name}'"
        )));
    }

    struct RawShdr {
        name_off: u32,
        sh_type: u32,
        flags: u64,
        offset: usize,
        size: usize,
        link: u32,
        info: u32,
        addralign: u64,
    }

    let mut shdrs = Vec::with_capacity(shnum);
    for i in 0..shnum {
        let o = shoff + i * shentsize;
        shdrs.push(RawShdr {
            name_off: read_u32(data, o)?,
            sh_type: read_u32(data, o + 4)?,
            flags: read_u64(data, o + 8)?,
            offset: read_u64(data, o + 24)? as usize,
            size: read_u64(data, o + 32)? as usize,
            link: read_u32(data, o + 40)?,
            info: read_u32(data, o + 44)?,
            addralign: read_u64(data, o + 48)?,
        });
    }

    let shstrtab = if shstrndx < shdrs.len() {
        let s = &shdrs[shstrndx];
        data.get(s.offset..s.offset + s.size).unwrap_or(&[])
    } else {
        &[]
    };

    if e_type == 3 {
        // ET_DYN shared object
        let mut exported = Vec::new();
        let mut soname = Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(name)
            .to_owned();
        for sh in &shdrs {
            if sh.sh_type == 11 {
                // SHT_DYNSYM
                let str_idx = sh.link as usize;
                let strtab = shdrs
                    .get(str_idx)
                    .and_then(|s| data.get(s.offset..s.offset + s.size))
                    .unwrap_or(&[]);
                let count = sh.size / 24;
                for i in 1..count {
                    let so = sh.offset + i * 24;
                    let st_name = read_u32(data, so)? as usize;
                    let st_info = data[so + 4];
                    let st_shndx = read_u16(data, so + 6)?;
                    let bind = st_info >> 4;
                    if st_shndx != 0 && (bind == 1 || bind == 2) {
                        let sname = read_cstr(strtab, st_name);
                        if !sname.is_empty() {
                            exported.push(sname);
                        }
                    }
                }
            } else if sh.sh_type == 6 {
                // SHT_DYNAMIC: look for DT_SONAME (14)
                let str_idx = sh.link as usize;
                let strtab = shdrs
                    .get(str_idx)
                    .and_then(|s| data.get(s.offset..s.offset + s.size))
                    .unwrap_or(&[]);
                let mut pos = sh.offset;
                while pos + 16 <= sh.offset + sh.size {
                    let tag = read_i64(data, pos)?;
                    let val = read_u64(data, pos + 8)?;
                    if tag == 0 {
                        break;
                    }
                    if tag == 14 {
                        let s = read_cstr(strtab, val as usize);
                        if !s.is_empty() {
                            soname = s;
                        }
                    }
                    pos += 16;
                }
            }
        }
        return Ok(ParsedUnit::SharedLib(ParsedSharedLib {
            install_name: soname,
            symbols: exported,
        }));
    }

    if e_type != 1 {
        return Err(LinkError::new(format!(
            "unsupported ELF e_type {e_type} in '{name}'"
        )));
    }

    // ET_REL
    let mut sec_map: Vec<Option<usize>> = vec![None; shdrs.len()];
    let mut sections = Vec::new();
    for (idx, sh) in shdrs.iter().enumerate() {
        let sname = read_cstr(shstrtab, sh.name_off as usize);
        let is_alloc = (sh.flags & 0x2) != 0;
        if !is_alloc && sh.sh_type != 7 {
            continue;
        }
        let is_nobits = sh.sh_type == 8;
        let sec_data = if is_nobits {
            vec![0u8; sh.size]
        } else {
            data.get(sh.offset..sh.offset + sh.size)
                .ok_or_else(|| LinkError::new(format!("truncated section '{sname}' in '{name}'")))?
                .to_vec()
        };
        let keep = (sh.flags & 0x200000) != 0 // SHF_GNU_RETAIN
            || sh.sh_type == 7 // SHT_NOTE
            || sh.sh_type == 14 // SHT_INIT_ARRAY
            || sh.sh_type == 15 // SHT_FINI_ARRAY
            || sname.starts_with(".init_array")
            || sname.starts_with(".fini_array");
        sec_map[idx] = Some(sections.len());
        sections.push(ParsedSection {
            name: sname,
            segment: String::new(),
            align: sh.addralign.max(1),
            flags: sh.flags,
            data: sec_data,
            is_alloc,
            is_exec: (sh.flags & 0x4) != 0,
            is_write: (sh.flags & 0x1) != 0,
            is_nobits,
            keep,
            relocs: Vec::new(),
        });
    }

    let mut symbols = Vec::new();
    for sh in &shdrs {
        if sh.sh_type == 2 {
            // SHT_SYMTAB
            let strtab = shdrs
                .get(sh.link as usize)
                .and_then(|s| data.get(s.offset..s.offset + s.size))
                .unwrap_or(&[]);
            let count = sh.size / 24;
            for i in 0..count {
                let so = sh.offset + i * 24;
                let st_name = read_u32(data, so)? as usize;
                let st_info = data[so + 4];
                let st_shndx = read_u16(data, so + 6)?;
                let st_value = read_u64(data, so + 8)?;
                let st_size = read_u64(data, so + 16)?;
                let bind = match st_info >> 4 {
                    0 => SymbolBinding::Local,
                    2 => SymbolBinding::Weak,
                    _ => SymbolBinding::Global,
                };
                let is_common = st_shndx == 0xFFF2;
                let is_abs = st_shndx == 0xFFF1;
                let section_index = if st_shndx == 0 || is_common || is_abs {
                    None
                } else {
                    sec_map.get(st_shndx as usize).copied().flatten()
                };
                symbols.push(ParsedSymbol {
                    name: read_cstr(strtab, st_name),
                    binding: bind,
                    section_index,
                    offset: st_value,
                    size: st_size,
                    is_common,
                    is_abs,
                });
            }
            break;
        }
    }

    // Parse SHT_RELA (4)
    for sh in &shdrs {
        if sh.sh_type != 4 {
            continue;
        }
        let Some(target_sec) = sec_map.get(sh.info as usize).copied().flatten() else {
            continue;
        };
        let count = sh.size / 24;
        for i in 0..count {
            let ro = sh.offset + i * 24;
            let r_offset = read_u64(data, ro)?;
            let r_info = read_u64(data, ro + 8)?;
            let r_addend = read_i64(data, ro + 16)?;
            let sym_index = (r_info >> 32) as usize;
            let r_type = (r_info & 0xFFFF_FFFF) as u32;
            let kind = map_elf_reloc(format, r_type, name)?;
            sections[target_sec].relocs.push(ParsedReloc {
                offset: r_offset,
                kind,
                sym_index,
                target_section_index: None,
                addend: r_addend,
            });
        }
    }

    Ok(ParsedUnit::Object(ParsedObject {
        name: name.to_owned(),
        sections,
        symbols,
    }))
}

fn map_elf_reloc(
    format: LinkTargetFormat,
    r_type: u32,
    unit_name: &str,
) -> Result<LinkRelocKind, LinkError> {
    match format {
        LinkTargetFormat::Elf64Aarch64 => match r_type {
            257 => Ok(LinkRelocKind::Aarch64Abs64),
            275 => Ok(LinkRelocKind::Aarch64AdrPrelPgHi21),
            277 => Ok(LinkRelocKind::Aarch64AddAbsLo12Nc),
            286 => Ok(LinkRelocKind::Aarch64Ldst64AbsLo12Nc),
            282 => Ok(LinkRelocKind::Aarch64Jump26),
            283 => Ok(LinkRelocKind::Aarch64Call26),
            311 => Ok(LinkRelocKind::Aarch64AdrGotPage),
            312 => Ok(LinkRelocKind::Aarch64Ld64GotLo12Nc),
            other => Err(LinkError::new(format!(
                "unsupported AArch64 ELF reloc type {other} in '{unit_name}'"
            ))),
        },
        LinkTargetFormat::Elf64X86_64 => match r_type {
            1 => Ok(LinkRelocKind::X86Abs64),
            2 => Ok(LinkRelocKind::X86Pc32),
            4 => Ok(LinkRelocKind::X86Plt32),
            9 => Ok(LinkRelocKind::X86Gotpcrel),
            41 | 42 => Ok(LinkRelocKind::X86RexGotpcrelx),
            other => Err(LinkError::new(format!(
                "unsupported x86_64 ELF reloc type {other} in '{unit_name}'"
            ))),
        },
        LinkTargetFormat::MachoArm64 => Err(LinkError::new("ELF reloc in Mach-O mode")),
    }
}

fn parse_macho_unit(
    name: &str,
    data: &[u8],
    format: LinkTargetFormat,
) -> Result<ParsedUnit, LinkError> {
    if format != LinkTargetFormat::MachoArm64 {
        return Err(LinkError::new(format!(
            "cannot link Mach-O '{name}' into ELF target"
        )));
    }
    if data.len() < 32 {
        return Err(LinkError::new(format!("truncated Mach-O '{name}'")));
    }
    let filetype = read_u32(data, 12)?;
    let ncmds = read_u32(data, 16)? as usize;
    let flags = read_u32(data, 24)?;
    let subsections_via_symbols = (flags & 0x2000) != 0;

    if filetype == 6 {
        // MH_DYLIB
        let mut install_name = name.to_owned();
        let mut symoff = 0usize;
        let mut nsyms = 0usize;
        let mut stroff = 0usize;
        let mut strsize = 0usize;
        let mut pos = 32;
        for _ in 0..ncmds {
            if pos + 8 > data.len() {
                break;
            }
            let cmd = read_u32(data, pos)?;
            let cmdsize = read_u32(data, pos + 4)? as usize;
            if cmd == 0x0D && pos + 24 <= data.len() {
                // LC_ID_DYLIB
                let str_off = read_u32(data, pos + 8)? as usize;
                if pos + str_off < pos + cmdsize {
                    install_name = read_cstr(&data[pos..pos + cmdsize], str_off);
                }
            } else if cmd == 0x02 && pos + 24 <= data.len() {
                symoff = read_u32(data, pos + 8)? as usize;
                nsyms = read_u32(data, pos + 12)? as usize;
                stroff = read_u32(data, pos + 16)? as usize;
                strsize = read_u32(data, pos + 20)? as usize;
            }
            pos += cmdsize;
        }
        let mut exported = Vec::new();
        if symoff > 0 && stroff + strsize <= data.len() {
            let strtab = &data[stroff..stroff + strsize];
            for i in 0..nsyms {
                let no = symoff + i * 16;
                if no + 16 > data.len() {
                    break;
                }
                let n_strx = read_u32(data, no)? as usize;
                let n_type = data[no + 4];
                if (n_type & 0x01) != 0 && (n_type & 0x0E) == 0x0E {
                    let sname = read_cstr(strtab, n_strx);
                    if !sname.is_empty() {
                        exported.push(sname);
                    }
                }
            }
        }
        return Ok(ParsedUnit::SharedLib(ParsedSharedLib {
            install_name,
            symbols: exported,
        }));
    }

    if filetype != 1 {
        return Err(LinkError::new(format!(
            "unsupported Mach-O filetype {filetype} in '{name}'"
        )));
    }

    // MH_OBJECT
    struct RawMachoSect {
        sectname: String,
        segname: String,
        addr: u64,
        size: u64,
        offset: usize,
        align: u64,
        reloff: usize,
        nreloc: usize,
        flags: u32,
    }

    let mut raw_sects: Vec<RawMachoSect> = Vec::new();
    let mut symoff = 0usize;
    let mut nsyms = 0usize;
    let mut stroff = 0usize;
    let mut strsize = 0usize;

    let mut pos = 32;
    for _ in 0..ncmds {
        if pos + 8 > data.len() {
            break;
        }
        let cmd = read_u32(data, pos)?;
        let cmdsize = read_u32(data, pos + 4)? as usize;
        if cmd == 0x19 && pos + 72 <= data.len() {
            // LC_SEGMENT_64
            let nsects = read_u32(data, pos + 64)? as usize;
            let mut sp = pos + 72;
            for _ in 0..nsects {
                if sp + 80 > data.len() {
                    break;
                }
                let sectname = read_cstr(&data[sp..sp + 16], 0);
                let segname = read_cstr(&data[sp + 16..sp + 32], 0);
                let addr = read_u64(data, sp + 32)?;
                let size = read_u64(data, sp + 40)?;
                let offset = read_u32(data, sp + 48)? as usize;
                let align_pow = read_u32(data, sp + 52)?;
                let reloff = read_u32(data, sp + 56)? as usize;
                let nreloc = read_u32(data, sp + 60)? as usize;
                let sflags = read_u32(data, sp + 64)?;
                raw_sects.push(RawMachoSect {
                    sectname,
                    segname,
                    addr,
                    size,
                    offset,
                    align: 1u64 << align_pow.min(16),
                    reloff,
                    nreloc,
                    flags: sflags,
                });
                sp += 80;
            }
        } else if cmd == 0x02 && pos + 24 <= data.len() {
            symoff = read_u32(data, pos + 8)? as usize;
            nsyms = read_u32(data, pos + 12)? as usize;
            stroff = read_u32(data, pos + 16)? as usize;
            strsize = read_u32(data, pos + 20)? as usize;
        }
        pos += cmdsize;
    }

    let strtab = data
        .get(stroff..stroff + strsize)
        .ok_or_else(|| LinkError::new(format!("truncated strtab in '{name}'")))?;

    struct RawMachoSym {
        name: String,
        n_type: u8,
        n_sect: u8,
        n_desc: u16,
        n_value: u64,
    }
    let mut raw_syms = Vec::with_capacity(nsyms);
    for i in 0..nsyms {
        let no = symoff + i * 16;
        if no + 16 > data.len() {
            return Err(LinkError::new(format!("truncated symtab in '{name}'")));
        }
        let n_strx = read_u32(data, no)? as usize;
        let n_type = data[no + 4];
        let n_sect = data[no + 5];
        let n_desc = read_u16(data, no + 6)?;
        let n_value = read_u64(data, no + 8)?;
        raw_syms.push(RawMachoSym {
            name: read_cstr(strtab, n_strx),
            n_type,
            n_sect,
            n_desc,
            n_value,
        });
    }

    // Split sections at symbol boundaries when MH_SUBSECTIONS_VIA_SYMBOLS is set.
    let mut sections: Vec<ParsedSection> = Vec::new();
    // Map (1-based raw section index, offset_in_raw_sect) -> (parsed_sec_idx, local_offset)
    let mut raw_subsec_ranges: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); raw_sects.len()];

    for (raw_idx, rs) in raw_sects.iter().enumerate() {
        let sect_type = rs.flags & 0xFF;
        // Skip debug sections
        if rs.segname == "__DWARF" {
            continue;
        }
        let is_nobits = sect_type == 0x1; // S_ZEROFILL
        let is_exec = (rs.flags & 0x8000_0000) != 0 || rs.sectname == "__text";
        let is_write = rs.segname == "__DATA" || rs.segname == "__DATA_CONST";
        let keep = (rs.flags & 0x1000_0000) != 0 // S_ATTR_NO_DEAD_STRIP
            || sect_type == 0x09 // S_MOD_INIT_FUNC_POINTERS
            || sect_type == 0x0A // S_MOD_TERM_FUNC_POINTERS
            || rs.sectname == "__cstring";

        let raw_data = if is_nobits {
            vec![0u8; rs.size as usize]
        } else if rs.size == 0 {
            Vec::new()
        } else {
            data.get(rs.offset..rs.offset + rs.size as usize)
                .ok_or_else(|| {
                    LinkError::new(format!(
                        "truncated section {},{} in '{name}'",
                        rs.segname, rs.sectname
                    ))
                })?
                .to_vec()
        };

        let mut split_offs = vec![0u64, rs.size];
        if subsections_via_symbols && sect_type != 0x02
        /* not S_CSTRING_LITERALS */
        {
            let one_based = (raw_idx + 1) as u8;
            for sym in &raw_syms {
                if (sym.n_type & 0xE0) == 0
                    && (sym.n_type & 0x0E) == 0x0E
                    && sym.n_sect == one_based
                {
                    let rel = sym.n_value.saturating_sub(rs.addr);
                    if rel <= rs.size {
                        split_offs.push(rel);
                    }
                }
            }
        }
        split_offs.sort_unstable();
        split_offs.dedup();

        for win in split_offs.windows(2) {
            let start = win[0];
            let end = win[1];
            if start == end && rs.size > 0 {
                continue;
            }
            let sec_idx = sections.len();
            sections.push(ParsedSection {
                name: rs.sectname.clone(),
                segment: rs.segname.clone(),
                align: rs.align,
                flags: u64::from(rs.flags),
                data: raw_data[start as usize..end as usize].to_vec(),
                is_alloc: true,
                is_exec,
                is_write,
                is_nobits,
                keep,
                relocs: Vec::new(),
            });
            raw_subsec_ranges[raw_idx].push((start, end, sec_idx));
        }
    }

    let locate_in_raw = |raw_idx: usize, rel_off: u64| -> Option<(usize, u64)> {
        let ranges = raw_subsec_ranges.get(raw_idx)?;
        for &(st, en, sidx) in ranges {
            if rel_off >= st && (rel_off < en || (st == en && rel_off == st)) {
                return Some((sidx, rel_off - st));
            }
        }
        ranges
            .last()
            .map(|&(st, _, sidx)| (sidx, rel_off.saturating_sub(st)))
    };

    let mut symbols = Vec::with_capacity(raw_syms.len());
    for sym in &raw_syms {
        // Ignore N_STAB debug symbols
        if (sym.n_type & 0xE0) != 0 {
            symbols.push(ParsedSymbol {
                name: String::new(),
                binding: SymbolBinding::Local,
                section_index: None,
                offset: 0,
                size: 0,
                is_common: false,
                is_abs: false,
            });
            continue;
        }
        let n_type_masked = sym.n_type & 0x0E;
        let is_ext = (sym.n_type & 0x01) != 0;
        let is_weak = (sym.n_desc & 0x0080) != 0; // N_WEAK_DEF
        let binding = if !is_ext {
            SymbolBinding::Local
        } else if is_weak {
            SymbolBinding::Weak
        } else {
            SymbolBinding::Global
        };

        if n_type_masked == 0x0E && sym.n_sect > 0 {
            let raw_idx = (sym.n_sect - 1) as usize;
            let rel = sym.n_value.saturating_sub(raw_sects[raw_idx].addr);
            if let Some((sec_idx, local_off)) = locate_in_raw(raw_idx, rel) {
                symbols.push(ParsedSymbol {
                    name: sym.name.clone(),
                    binding,
                    section_index: Some(sec_idx),
                    offset: local_off,
                    size: 0,
                    is_common: false,
                    is_abs: false,
                });
                continue;
            }
        }

        symbols.push(ParsedSymbol {
            name: sym.name.clone(),
            binding,
            section_index: None,
            offset: 0,
            size: sym.n_value,
            is_common: n_type_masked == 0x00 && is_ext && sym.n_value > 0,
            is_abs: n_type_masked == 0x02,
        });
    }

    // Parse Mach-O relocations per raw section
    for (raw_idx, rs) in raw_sects.iter().enumerate() {
        if raw_subsec_ranges[raw_idx].is_empty() {
            continue;
        }
        let mut pending_addend: Option<i64> = None;
        for ri in 0..rs.nreloc {
            let ro = rs.reloff + ri * 8;
            if ro + 8 > data.len() {
                break;
            }
            let r_address = read_u32(data, ro)? as u64;
            let r_info = read_u32(data, ro + 4)?;
            let r_symbolnum = (r_info & 0x00FF_FFFF) as usize;
            let r_extern = ((r_info >> 27) & 1) != 0;
            let r_type = (r_info >> 28) & 0xF;

            if r_type == 10 {
                // ARM64_RELOC_ADDEND: sign-extend 24-bit value
                let raw24 = (r_symbolnum as i32) << 8 >> 8;
                pending_addend = Some(i64::from(raw24));
                continue;
            }

            let addend = pending_addend.take().unwrap_or(0);
            let kind = match r_type {
                0 => LinkRelocKind::MachoArm64Unsigned64,
                2 => LinkRelocKind::MachoArm64Branch26,
                3 => LinkRelocKind::MachoArm64Page21,
                4 => LinkRelocKind::MachoArm64Pageoff12,
                5 => LinkRelocKind::MachoArm64GotLoadPage21,
                6 => LinkRelocKind::MachoArm64GotLoadPageoff12,
                7 => LinkRelocKind::MachoArm64PointerToGot,
                other => {
                    return Err(LinkError::new(format!(
                        "unsupported Mach-O ARM64 reloc type {other} in '{name}'"
                    )));
                }
            };

            let Some((sec_idx, local_off)) = locate_in_raw(raw_idx, r_address) else {
                continue;
            };

            if r_extern {
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind,
                    sym_index: r_symbolnum,
                    target_section_index: None,
                    addend,
                });
            } else {
                // r_symbolnum is 1-based section index; create/use a section-local reference.
                let target_raw_idx = r_symbolnum.saturating_sub(1);
                let target_sec = raw_subsec_ranges
                    .get(target_raw_idx)
                    .and_then(|r| r.first())
                    .map(|(_, _, s)| *s);
                sections[sec_idx].relocs.push(ParsedReloc {
                    offset: local_off,
                    kind,
                    sym_index: usize::MAX,
                    target_section_index: target_sec,
                    addend,
                });
            }
        }
    }

    Ok(ParsedUnit::Object(ParsedObject {
        name: name.to_owned(),
        sections,
        symbols,
    }))
}

fn parse_tbd_stub(name: &str, data: &[u8]) -> Result<ParsedSharedLib, LinkError> {
    let text = std::str::from_utf8(data)
        .map_err(|_| LinkError::new(format!("non-UTF8 .tbd stub '{name}'")))?;
    let mut install_name = String::new();
    let mut symbols = BTreeSet::new();
    let mut reexports = Vec::new();
    let mut in_exports = false;
    let mut in_symbols = false;
    let mut in_reexports = false;
    let mut in_reexport_libs = false;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("install-name:") {
            if install_name.is_empty() {
                install_name = rest.trim().trim_matches('\'').trim_matches('"').to_owned();
            }
            continue;
        }
        if trimmed == "exports:" {
            in_exports = true;
            in_reexports = false;
            in_symbols = false;
            continue;
        }
        if trimmed == "reexported-libraries:" {
            in_reexports = true;
            in_exports = false;
            in_symbols = false;
            continue;
        }
        if in_reexports {
            if let Some(rest) = trimmed.strip_prefix("libraries:") {
                in_reexport_libs = true;
                collect_bracket_items(rest, &mut reexports);
                if rest.contains(']') {
                    in_reexport_libs = false;
                }
                continue;
            }
            if in_reexport_libs {
                collect_bracket_items(trimmed, &mut reexports);
                if trimmed.contains(']') {
                    in_reexport_libs = false;
                }
                continue;
            }
        }
        if in_exports {
            if let Some(rest) = trimmed.strip_prefix("symbols:") {
                in_symbols = true;
                collect_bracket_items_set(rest, &mut symbols);
                if rest.contains(']') {
                    in_symbols = false;
                }
                continue;
            }
            if in_symbols {
                collect_bracket_items_set(trimmed, &mut symbols);
                if trimmed.contains(']') {
                    in_symbols = false;
                }
            }
        }
    }

    // Recursively load reexported .tbd files if present next to SDK root.
    if !reexports.is_empty() {
        let sdk_base = Path::new("/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk");
        if sdk_base.is_dir() {
            for reexp in reexports {
                let rel = reexp.trim_start_matches('/');
                let tbd_path = sdk_base.join(rel).with_extension("tbd");
                if tbd_path.is_file()
                    && let Ok(sub_bytes) = fs::read(&tbd_path)
                    && let Ok(sub) = parse_tbd_stub(&tbd_path.to_string_lossy(), &sub_bytes)
                {
                    for s in sub.symbols {
                        symbols.insert(s);
                    }
                }
            }
        }
    }

    if install_name.is_empty() {
        install_name = name.to_owned();
    }

    Ok(ParsedSharedLib {
        install_name,
        symbols: symbols.into_iter().collect(),
    })
}

fn collect_bracket_items(s: &str, out: &mut Vec<String>) {
    let cleaned = s.trim().trim_start_matches('[').trim_end_matches(']');
    for part in cleaned.split(',') {
        let item = part.trim().trim_matches('\'').trim_matches('"');
        if !item.is_empty() {
            out.push(item.to_owned());
        }
    }
}

fn collect_bracket_items_set(s: &str, out: &mut BTreeSet<String>) {
    let cleaned = s.trim().trim_start_matches('[').trim_end_matches(']');
    for part in cleaned.split(',') {
        let item = part.trim().trim_matches('\'').trim_matches('"');
        if !item.is_empty() {
            out.insert(item.to_owned());
        }
    }
}
