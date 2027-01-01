#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple};
use mimoid_native::aarch64::emit_aarch64_program_with_options;
use mimoid_native::x86_64::emit_x86_64_program_with_options;
use mimoid_native::{
    NativeObject, NativeOsKind, NativeReloc, NativeSymbol, RelocKind, RelocTarget, coff, elf,
    emit_native_with_options, macho,
};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        Some(TargetTriple::X86_64PcWindowsMsvc)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some(TargetTriple::X86_64PcWindowsGnu)
    } else {
        None
    }
}

fn target_os_kind(target: TargetTriple) -> NativeOsKind {
    match target {
        TargetTriple::Aarch64AppleDarwin => NativeOsKind::Darwin,
        TargetTriple::Aarch64UnknownLinuxGnu | TargetTriple::X86_64UnknownLinuxGnu => {
            NativeOsKind::LinuxGnu
        }
        TargetTriple::X86_64UnknownLinuxMusl => NativeOsKind::LinuxMusl,
        TargetTriple::X86_64PcWindowsGnu => NativeOsKind::WindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc => NativeOsKind::WindowsMsvc,
        other => panic!("unexpected native target {other:?}"),
    }
}

fn is_aarch64_target(target: TargetTriple) -> bool {
    matches!(
        target,
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu
    )
}

fn find_tool(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{name}.exe"));
            if with_exe.is_file() {
                return Some(with_exe.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0159_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_file_new_synced(path: &Path, bytes: &[u8], executable: bool) {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o755);
    }
    #[cfg(not(unix))]
    let _ = executable;
    let mut file = opts.open(path).expect("create_new file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
    drop(file);
}

fn make_func(
    name: &str,
    is_pub: bool,
    params: Vec<usize>,
    ret_type: ValType,
    blocks: Vec<SsaBlock>,
) -> SsaFunc {
    let mut max_vreg = params.iter().copied().max().map_or(0, |m| m + 1);
    for b in &blocks {
        for &p in &b.params {
            max_vreg = max_vreg.max(p + 1);
        }
        for inst in &b.insts {
            match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstStr { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::Copy { dst, .. } => {
                    max_vreg = max_vreg.max(*dst + 1);
                }
                _ => {}
            }
        }
    }
    SsaFunc {
        name: name.to_owned(),
        is_pub,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type,
        num_vregs: max_vreg,
        vreg_types: vec![ValType::Unknown; max_vreg],
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn make_program(funcs: Vec<SsaFunc>) -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    }
}

fn dummy_program() -> SsaProgram {
    make_program(vec![make_func(
        "dummy",
        true,
        vec![],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::ConstInt { dst: 0, val: 0 }],
            term: SsaTerm::Return { val: 0 },
        }],
    )])
}

fn emit_raw_obj(
    program: &SsaProgram,
    target: TargetTriple,
    opts: &CompileOptions,
    as_exe: bool,
) -> NativeObject {
    let os = target_os_kind(target);
    if is_aarch64_target(target) {
        emit_aarch64_program_with_options(program, os, opts, as_exe)
            .expect("emit_aarch64_program_with_options")
    } else {
        emit_x86_64_program_with_options(program, os, opts, as_exe)
            .expect("emit_x86_64_program_with_options")
    }
}

fn sym_bounds(obj: &NativeObject, name: &str) -> (usize, usize) {
    let sym = obj
        .symbols
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("symbol {name} not found"));
    let start = sym.offset;
    let end = obj
        .symbols
        .iter()
        .filter(|s| s.offset > start)
        .map(|s| s.offset)
        .min()
        .unwrap_or(obj.text.len());
    (start, end)
}

fn export_runtime_harness_obj(target: TargetTriple, metering: MeteringMode) -> Vec<u8> {
    let mut opts = CompileOptions {
        emit: EmitKind::Exe,
        target,
        ..CompileOptions::default()
    };
    opts.limits.metering = metering;
    let mut obj = emit_raw_obj(&dummy_program(), target, &opts, true);
    let os = target_os_kind(target);
    let prefix = if os == NativeOsKind::Darwin { "_" } else { "" };

    // Remove standalone entry so linking with C harness does not collide.
    obj.entry_offset = None;
    obj.symbols
        .retain(|s| s.name != "_main" && s.name != "_start");

    let mut aliases = Vec::new();
    for sym in &obj.symbols {
        let alias = match sym.name.as_str() {
            "__mimoid_alloc" => Some(format!("{prefix}test_mimoid_alloc")),
            "__mimoid_is_string" => Some(format!("{prefix}test_mimoid_is_string")),
            "__mimoid_reset_heap" => Some(format!("{prefix}test_mimoid_reset_heap")),
            _ => None,
        };
        if let Some(name) = alias {
            aliases.push(NativeSymbol {
                name,
                offset: sym.offset,
                is_global: true,
            });
        }
    }
    obj.symbols.extend(aliases);

    // Append tiny helper returning &Data(0).
    let helper_off = obj.text.len();
    if is_aarch64_target(target) {
        // adrp x0, Data(0); add x0, x0, #0; ret
        obj.text.extend_from_slice(&0x9000_0000u32.to_le_bytes());
        obj.text.extend_from_slice(&0x9100_0000u32.to_le_bytes());
        obj.text.extend_from_slice(&0xD65F_03C0u32.to_le_bytes());
        obj.relocs.push(NativeReloc {
            offset: helper_off,
            kind: RelocKind::Aarch64AdrpAddPage21,
            target: RelocTarget::Data(0),
        });
    } else {
        // lea rax, [rip + Data(0)]; ret
        obj.text.extend_from_slice(&[0x48, 0x8D, 0x05, 0, 0, 0, 0]);
        obj.text.push(0xC3);
        obj.relocs.push(NativeReloc {
            offset: helper_off + 3,
            kind: RelocKind::X86LeaRipRel32,
            target: RelocTarget::Data(0),
        });
    }
    obj.symbols.push(NativeSymbol {
        name: format!("{prefix}test_mimoid_data_ptr"),
        offset: helper_off,
        is_global: true,
    });

    match os {
        NativeOsKind::Darwin => macho::emit_macho_obj(&obj),
        NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl => {
            let machine = if is_aarch64_target(target) {
                elf::ElfMachine::Aarch64
            } else {
                elf::ElfMachine::X86_64
            };
            elf::emit_elf_obj(&obj, machine, os)
        }
        NativeOsKind::WindowsGnu | NativeOsKind::WindowsMsvc => coff::emit_coff_obj(&obj, os),
    }
}

fn compile_and_run_c(target: TargetTriple, obj_bytes: &[u8], c_src: &str, tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let obj_name = if cfg!(windows) {
        "runtime.obj"
    } else {
        "runtime.o"
    };
    let obj_path = dir.join(obj_name);
    let c_path = dir.join("harness.c");
    let exe_name = if cfg!(windows) {
        "harness.exe"
    } else {
        "harness"
    };
    let exe_path = dir.join(exe_name);
    write_file_new_synced(&obj_path, obj_bytes, false);
    write_file_new_synced(&c_path, c_src.as_bytes(), false);

    let cc_out = if matches!(target, TargetTriple::X86_64PcWindowsMsvc) {
        if let Some(cl) = find_tool("cl") {
            Command::new(cl)
                .current_dir(&dir)
                .arg("/nologo")
                .arg("/O2")
                .arg(format!("/Fe:{}", exe_path.display()))
                .arg(&c_path)
                .arg(&obj_path)
                .arg("kernel32.lib")
                .output()
                .expect("invoke cl.exe")
        } else if let Some(clang) = find_tool("clang") {
            Command::new(clang)
                .arg("-O2")
                .arg(&c_path)
                .arg(&obj_path)
                .arg("-lkernel32")
                .arg("-o")
                .arg(&exe_path)
                .output()
                .expect("invoke clang")
        } else {
            panic!("neither cl.exe nor clang found on windows-msvc host");
        }
    } else {
        let compiler = find_tool("cc")
            .or_else(|| find_tool("clang"))
            .or_else(|| find_tool("gcc"))
            .expect("no C compiler (cc/clang/gcc) found");
        let mut cmd = Command::new(compiler);
        cmd.arg("-O2").arg(&c_path).arg(&obj_path);
        if cfg!(windows) {
            cmd.arg("-lkernel32");
        }
        cmd.arg("-o").arg(&exe_path);
        cmd.output().expect("invoke C compiler")
    };
    assert!(
        cc_out.status.success(),
        "C compile/link failed ({tag}):\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cc_out.stdout),
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let run_out = busy_exe::output(&mut Command::new(&exe_path));
    let _ = fs::remove_dir_all(&dir);
    run_out
}

fn run_standalone_exe(program: &SsaProgram, target: TargetTriple, tag: &str) -> Output {
    let opts = CompileOptions {
        emit: EmitKind::Exe,
        target,
        ..CompileOptions::default()
    };
    let bin = emit_native_with_options(program, &opts, &AbiManifest::default())
        .expect("emit_native_with_options");
    let dir = make_temp_dir(tag);
    let exe_name = if cfg!(windows) { "prog.exe" } else { "prog" };
    let exe_path = dir.join(exe_name);
    write_file_new_synced(&exe_path, &bin, true);
    let out = busy_exe::output(&mut Command::new(&exe_path));
    let _ = fs::remove_dir_all(&dir);
    out
}

const C_COMMON_PRELUDE: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#ifndef MAP_ANONYMOUS
#define MAP_ANONYMOUS MAP_ANON
#endif
#endif

extern uint64_t test_mimoid_alloc(uint64_t size);
extern uint64_t test_mimoid_is_string(uint64_t val);
extern uint8_t *test_mimoid_data_ptr(void);

#define TAG_STRING     0x53545200u
#define OFF_HEAP_BASE  0
#define OFF_HEAP_CUR   8
#define OFF_HEAP_END   16
#define OFF_HEAP_USED  48
#define OFF_ERR        64
#define OFF_ARENA_HEAD 120

static uint64_t rd64(const uint8_t *base, size_t off) {
    uint64_t v = 0;
    memcpy(&v, base + off, 8);
    return v;
}

static void wr64(uint8_t *base, size_t off, uint64_t v) {
    memcpy(base + off, &v, 8);
}

static void write_str_obj(uint64_t ptr) {
    uint32_t rc = 1;
    uint32_t tag = TAG_STRING;
    uint64_t len = 0;
    memcpy((void *)(uintptr_t)ptr, &rc, 4);
    memcpy((void *)(uintptr_t)(ptr + 4), &tag, 4);
    memcpy((void *)(uintptr_t)(ptr + 8), &len, 8);
}

typedef struct {
    uint8_t *base;
    uint8_t *lo;
    uint8_t *hi;
    uint64_t gap;
    size_t arena_sz;
} TwoArenas;

static TwoArenas map_two_arenas_with_gap(void) {
    TwoArenas a;
    a.arena_sz = 64 * 1024;
#ifdef _WIN32
    a.base = (uint8_t *)VirtualAlloc(NULL, 3 * a.arena_sz, MEM_RESERVE, PAGE_NOACCESS);
    if (!a.base) { fprintf(stderr, "VirtualAlloc reserve failed\n"); exit(2); }
    if (!VirtualAlloc(a.base, a.arena_sz, MEM_COMMIT, PAGE_READWRITE)) {
        fprintf(stderr, "VirtualAlloc commit lo failed\n"); exit(2);
    }
    if (!VirtualAlloc(a.base + 2 * a.arena_sz, a.arena_sz, MEM_COMMIT, PAGE_READWRITE)) {
        fprintf(stderr, "VirtualAlloc commit hi failed\n"); exit(2);
    }
#else
    a.base = (uint8_t *)mmap(NULL, 3 * a.arena_sz, PROT_READ | PROT_WRITE,
                             MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (a.base == MAP_FAILED) { fprintf(stderr, "mmap failed\n"); exit(2); }
    if (munmap(a.base + a.arena_sz, a.arena_sz) != 0) {
        fprintf(stderr, "munmap middle gap failed\n"); exit(2);
    }
#endif
    a.lo = a.base;
    a.hi = a.base + 2 * a.arena_sz;
    a.gap = (uint64_t)(uintptr_t)(a.base + a.arena_sz + 64);
    return a;
}

static void unmap_two_arenas(TwoArenas a) {
#ifdef _WIN32
    VirtualFree(a.base, 0, MEM_RELEASE);
#else
    munmap(a.lo, a.arena_sz);
    munmap(a.hi, a.arena_sz);
#endif
}

static void setup_arena_header(uint8_t *arena, uint64_t prev, uint64_t bytes, uint64_t used_end) {
    wr64(arena, 0, prev);
    wr64(arena, 8, bytes);
    wr64(arena, 16, used_end);
    wr64(arena, 24, 0);
}
"#;

#[test]
fn adr0159_i1_multi_arena_strings_detected_regardless_of_address_order() {
    let Some(target) = host_target() else {
        return;
    };

    // Part 1: synthesized 2-arena linked lists in both address orders + real multi-arena allocs.
    let obj_bytes = export_runtime_harness_obj(target, MeteringMode::Disabled);
    let c_src = format!(
        r#"{C_COMMON_PRELUDE}
int main(void) {{
    uint8_t *data = test_mimoid_data_ptr();
    TwoArenas a = map_two_arenas_with_gap();

    // Case A: arena 2 at lower address than arena 1 (hi -> lo).
    uint64_t hi_str = (uint64_t)(uintptr_t)(a.hi + 32);
    uint64_t lo_str = (uint64_t)(uintptr_t)(a.lo + 32);
    write_str_obj(hi_str);
    write_str_obj(lo_str);
    setup_arena_header(a.hi, 0, a.arena_sz, hi_str + 32);
    setup_arena_header(a.lo, (uint64_t)(uintptr_t)a.hi, a.arena_sz, 0);
    wr64(data, OFF_HEAP_BASE, (uint64_t)(uintptr_t)a.hi);
    wr64(data, OFF_HEAP_CUR, lo_str + 32);
    wr64(data, OFF_HEAP_END, (uint64_t)(uintptr_t)(a.lo + a.arena_sz));
    wr64(data, OFF_ARENA_HEAD, (uint64_t)(uintptr_t)a.lo);

    if (test_mimoid_is_string(hi_str) != 1) {{ fprintf(stderr, "low-order arena1 failed\n"); return 10; }}
    if (test_mimoid_is_string(lo_str) != 1) {{ fprintf(stderr, "low-order arena2 failed\n"); return 11; }}

    // Case B: arena 2 at higher address than arena 1 (lo -> hi).
    setup_arena_header(a.lo, 0, a.arena_sz, lo_str + 32);
    setup_arena_header(a.hi, (uint64_t)(uintptr_t)a.lo, a.arena_sz, 0);
    wr64(data, OFF_HEAP_BASE, (uint64_t)(uintptr_t)a.lo);
    wr64(data, OFF_HEAP_CUR, hi_str + 32);
    wr64(data, OFF_HEAP_END, (uint64_t)(uintptr_t)(a.hi + a.arena_sz));
    wr64(data, OFF_ARENA_HEAD, (uint64_t)(uintptr_t)a.hi);

    if (test_mimoid_is_string(lo_str) != 1) {{ fprintf(stderr, "high-order arena1 failed\n"); return 12; }}
    if (test_mimoid_is_string(hi_str) != 1) {{ fprintf(stderr, "high-order arena2 failed\n"); return 13; }}

    unmap_two_arenas(a);

    // Case C: real multi-arena bump allocations including > 16 MiB single allocation.
    wr64(data, OFF_HEAP_BASE, 0);
    wr64(data, OFF_HEAP_CUR, 0);
    wr64(data, OFF_HEAP_END, 0);
    wr64(data, OFF_ARENA_HEAD, 0);

    uint64_t s1 = test_mimoid_alloc(32);
    write_str_obj(s1);
    uint64_t arena1 = rd64(data, OFF_ARENA_HEAD);
    if (arena1 == 0 || s1 != arena1 + 32) {{ fprintf(stderr, "arena1 layout mismatch\n"); return 14; }}
    if (rd64(arena1 ? (uint8_t *)(uintptr_t)arena1 : NULL, 0) != 0) {{ fprintf(stderr, "arena1 prev != 0\n"); return 15; }}
    if (rd64((uint8_t *)(uintptr_t)arena1, 24) != 0) {{ fprintf(stderr, "arena1 reserved != 0\n"); return 16; }}

#ifndef _WIN32
    // A block above 256 bytes is outside the arenas, and it ends the use of arena 1 (ADR 0239).
    uint64_t s3 = test_mimoid_alloc(16u * 1024u * 1024u);
    write_str_obj(s3);
    uint64_t s4 = test_mimoid_alloc(401);
    write_str_obj(s4);
    uint64_t s2 = test_mimoid_alloc(32);
    write_str_obj(s2);
    uint64_t arena2 = rd64(data, OFF_ARENA_HEAD);
    if (arena2 == arena1 || s2 != arena2 + 32) {{ fprintf(stderr, "arena2 not allocated\n"); return 17; }}
    if (rd64((uint8_t *)(uintptr_t)arena2, 0) != arena1) {{ fprintf(stderr, "arena2 prev != arena1\n"); return 18; }}
    if (rd64((uint8_t *)(uintptr_t)arena1, 16) != s1 + 32) {{ fprintf(stderr, "arena1 used_end mismatch\n"); return 19; }}
    if (test_mimoid_is_string(s1) != 1) {{ fprintf(stderr, "real s1 failed\n"); return 22; }}
    if (test_mimoid_is_string(s2) != 1) {{ fprintf(stderr, "real s2 failed\n"); return 23; }}
    if (test_mimoid_is_string(s3) != 1) {{ fprintf(stderr, "real s3 (16 MiB) failed\n"); return 24; }}
    if (test_mimoid_is_string(s4) != 1) {{ fprintf(stderr, "real s4 (span) failed\n"); return 25; }}
    write_str_obj(s4 + 32);
    if (test_mimoid_is_string(s4 + 32) != 0) {{ fprintf(stderr, "inside a span block\n"); return 26; }}
#else
    // Force arena 2 via 16 MiB alloc.
    (void)test_mimoid_alloc(16u * 1024u * 1024u);
    uint64_t arena2 = rd64(data, OFF_ARENA_HEAD);
    if (arena2 == 0 || arena2 == arena1) {{ fprintf(stderr, "arena2 not allocated\n"); return 17; }}
    if (rd64((uint8_t *)(uintptr_t)arena2, 0) != arena1) {{ fprintf(stderr, "arena2 prev != arena1\n"); return 18; }}
    if (rd64((uint8_t *)(uintptr_t)arena1, 16) != s1 + 32) {{ fprintf(stderr, "arena1 used_end mismatch\n"); return 19; }}

    // Force arena 3 via > 16 MiB single alloc.
    uint64_t s3 = test_mimoid_alloc(16u * 1024u * 1024u + 4096u);
    write_str_obj(s3);
    uint64_t arena3 = rd64(data, OFF_ARENA_HEAD);
    if (arena3 == 0 || arena3 == arena2) {{ fprintf(stderr, "arena3 not allocated\n"); return 20; }}
    if (rd64((uint8_t *)(uintptr_t)arena3, 8) < 16u * 1024u * 1024u + 4096u + 32u) {{
        fprintf(stderr, "arena3 bytes too small\n"); return 21;
    }}

    if (test_mimoid_is_string(s1) != 1) {{ fprintf(stderr, "real s1 failed\n"); return 22; }}
    if (test_mimoid_is_string(s3) != 1) {{ fprintf(stderr, "real s3 (>16MiB) failed\n"); return 23; }}
#endif
    return 0;
}}
"#
    );
    let out = compile_and_run_c(target, &obj_bytes, &c_src, "i1");
    assert!(
        out.status.success(),
        "adr0159_i1 C harness failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Part 2: end-to-end EmitKind::Exe returning arena-1 and later-arena heap strings.
    let prog_first = make_program(vec![make_func(
        "main",
        true,
        vec![],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstStr {
                    dst: 0,
                    text: "FIRST_ARENA_".to_owned(),
                },
                SsaInst::ConstStr {
                    dst: 1,
                    text: "OK".to_owned(),
                },
                // Allocated in arena 1.
                SsaInst::BinOp {
                    dst: 2,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 0,
                    rhs: 1,
                },
                // Double a 4 KiB string 13 times (4 KiB -> 32 MiB) to spill across multiple arenas.
                SsaInst::ConstStr {
                    dst: 3,
                    text: "x".repeat(4096),
                },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 3,
                }, // 8 KiB
                SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 4,
                    rhs: 4,
                }, // 16 KiB
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 5,
                    rhs: 5,
                }, // 32 KiB
                SsaInst::BinOp {
                    dst: 7,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 6,
                }, // 64 KiB
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 7,
                    rhs: 7,
                }, // 128 KiB
                SsaInst::BinOp {
                    dst: 9,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 8,
                    rhs: 8,
                }, // 256 KiB
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 9,
                    rhs: 9,
                }, // 512 KiB
                SsaInst::BinOp {
                    dst: 11,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 10,
                    rhs: 10,
                }, // 1 MiB
                SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 11,
                    rhs: 11,
                }, // 2 MiB
                SsaInst::BinOp {
                    dst: 13,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 12,
                    rhs: 12,
                }, // 4 MiB
                SsaInst::BinOp {
                    dst: 14,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 13,
                    rhs: 13,
                }, // 8 MiB
                SsaInst::BinOp {
                    dst: 15,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 14,
                    rhs: 14,
                }, // 16 MiB (arena 2)
                SsaInst::BinOp {
                    dst: 16,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 15,
                    rhs: 15,
                }, // 32 MiB (arena 3)
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    )]);
    let exe_first = run_standalone_exe(&prog_first, target, "i1_exe_first");
    assert!(
        exe_first.status.success(),
        "exe_first failed: {:?}",
        exe_first.status
    );
    assert_eq!(
        String::from_utf8_lossy(&exe_first.stdout),
        "FIRST_ARENA_OK\n"
    );

    let prog_last = make_program(vec![make_func(
        "main",
        true,
        vec![],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstStr {
                    dst: 0,
                    text: "x".repeat(4096),
                },
                SsaInst::BinOp {
                    dst: 1,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 0,
                    rhs: 0,
                },
                SsaInst::BinOp {
                    dst: 2,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 1,
                },
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 2,
                },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 3,
                },
                SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 4,
                    rhs: 4,
                },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 5,
                    rhs: 5,
                },
                SsaInst::BinOp {
                    dst: 7,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 6,
                },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 7,
                    rhs: 7,
                },
                SsaInst::BinOp {
                    dst: 9,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 8,
                    rhs: 8,
                },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 9,
                    rhs: 9,
                },
                SsaInst::BinOp {
                    dst: 11,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 10,
                    rhs: 10,
                },
                SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 11,
                    rhs: 11,
                }, // 16 MiB
                SsaInst::ConstStr {
                    dst: 13,
                    text: "FINAL_ARENA_".to_owned(),
                },
                SsaInst::ConstStr {
                    dst: 14,
                    text: "OK".to_owned(),
                },
                SsaInst::BinOp {
                    dst: 15,
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    lhs: 13,
                    rhs: 14,
                },
            ],
            term: SsaTerm::Return { val: 15 },
        }],
    )]);
    let exe_last = run_standalone_exe(&prog_last, target, "i1_exe_last");
    assert!(
        exe_last.status.success(),
        "exe_last failed: {:?}",
        exe_last.status
    );
    assert_eq!(
        String::from_utf8_lossy(&exe_last.stdout),
        "FINAL_ARENA_OK\n"
    );
}

#[test]
fn adr0159_i2_gap_and_unallocated_tail_return_zero() {
    let Some(target) = host_target() else {
        return;
    };
    let obj_bytes = export_runtime_harness_obj(target, MeteringMode::Disabled);
    let c_src = format!(
        r#"{C_COMMON_PRELUDE}
int main(void) {{
    uint8_t *data = test_mimoid_data_ptr();

    // Unallocated heap (ARENA_HEAD == 0) must return 0 without dereferencing.
    wr64(data, OFF_HEAP_BASE, 0);
    wr64(data, OFF_HEAP_CUR, 0);
    wr64(data, OFF_HEAP_END, 0);
    wr64(data, OFF_ARENA_HEAD, 0);
    if (test_mimoid_is_string(0x100000ULL) != 0) {{
        fprintf(stderr, "empty arena returned non-zero\n");
        return 1;
    }}

    TwoArenas a = map_two_arenas_with_gap();
    // Place valid-looking TAG_STRING headers in closed tail and head tail; they MUST still return 0.
    uint64_t lo_start = (uint64_t)(uintptr_t)(a.lo + 32);
    uint64_t hi_start = (uint64_t)(uintptr_t)(a.hi + 32);
    uint64_t closed_tail = lo_start + 16;
    uint64_t head_tail = hi_start + 16;
    write_str_obj(lo_start);
    write_str_obj(closed_tail);
    write_str_obj(hi_start);
    write_str_obj(head_tail);

    // Arena 1 (lo, closed) has used == 16 -> [lo_start, lo_start + 16)
    setup_arena_header(a.lo, 0, a.arena_sz, lo_start + 16);
    // Arena 2 (hi, head) has used == 16 -> [hi_start, hi_start + 16)
    setup_arena_header(a.hi, (uint64_t)(uintptr_t)a.lo, a.arena_sz, 0);
    wr64(data, OFF_HEAP_BASE, (uint64_t)(uintptr_t)a.lo);
    wr64(data, OFF_HEAP_CUR, hi_start + 16);
    wr64(data, OFF_HEAP_END, (uint64_t)(uintptr_t)(a.hi + a.arena_sz));
    wr64(data, OFF_ARENA_HEAD, (uint64_t)(uintptr_t)a.hi);

    // Valid starts return 1.
    if (test_mimoid_is_string(lo_start) != 1) {{ fprintf(stderr, "lo_start != 1\n"); return 2; }}
    if (test_mimoid_is_string(hi_start) != 1) {{ fprintf(stderr, "hi_start != 1\n"); return 3; }}

    // Unmapped gap between arenas must not crash and must return 0.
    if (test_mimoid_is_string(a.gap) != 0) {{ fprintf(stderr, "gap != 0\n"); return 4; }}

    // Closed arena unallocated tail [used_end, arena + arena_bytes) must return 0.
    if (test_mimoid_is_string(closed_tail) != 0) {{ fprintf(stderr, "closed_tail != 0\n"); return 5; }}

    // Head arena unallocated tail [heap_cur, heap_end) must return 0.
    if (test_mimoid_is_string(head_tail) != 0) {{ fprintf(stderr, "head_tail != 0\n"); return 6; }}

    // Halfway inside a 16-byte allocation (arena + 32 + 8): only 8 bytes left, must return 0 without reading tag.
    if (test_mimoid_is_string(lo_start + 8) != 0) {{ fprintf(stderr, "lo_start+8 != 0\n"); return 7; }}
    if (test_mimoid_is_string(hi_start + 8) != 0) {{ fprintf(stderr, "hi_start+8 != 0\n"); return 8; }}

    unmap_two_arenas(a);
    return 0;
}}
"#
    );
    let out = compile_and_run_c(target, &obj_bytes, &c_src, "i2");
    assert!(
        out.status.success(),
        "adr0159_i2 failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn adr0159_i3_unsigned_bounds_and_overflow_safe() {
    // Part 1: verify no signed comparison jump instructions in as_exe __mimoid_is_string for all targets.
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64PcWindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        let opts = CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        };
        let obj = emit_raw_obj(&dummy_program(), target, &opts, true);
        let (start, end) = sym_bounds(&obj, "__mimoid_is_string");
        let code = &obj.text[start..end];
        if is_aarch64_target(target) {
            for (i, &chunk) in code.as_chunks::<4>().0.iter().enumerate() {
                let insn = u32::from_le_bytes(chunk);
                if (insn & 0xFF00_0010) == 0x5400_0000 {
                    let cond = insn & 0xF;
                    assert!(
                        !matches!(cond, 0xA..=0xD),
                        "target {target:?}: signed B.cond ({cond:#x}) at __mimoid_is_string+{:#x}",
                        i * 4
                    );
                }
            }
        } else {
            for i in 0..code.len().saturating_sub(1) {
                if code[i] == 0x0F {
                    let op2 = code[i + 1];
                    assert!(
                        !matches!(op2, 0x8C..=0x8F),
                        "target {target:?}: signed Jcc rel32 (0x0F {op2:#x}) at __mimoid_is_string+{i:#x}"
                    );
                }
            }
        }
    }

    // Part 2: runtime check on 64-bit boundary values.
    let Some(target) = host_target() else {
        return;
    };
    let obj_bytes = export_runtime_harness_obj(target, MeteringMode::Disabled);
    let c_src = format!(
        r#"{C_COMMON_PRELUDE}
int main(void) {{
    uint8_t *data = test_mimoid_data_ptr();
    // Sizes near 2^64 wrap around when they are rounded up: runtime error 4 since ADR 0239, not a
    // small block. Each is asked for before and after the switch to reclaiming values.
#ifndef _WIN32
    static const uint64_t below[] = {{1, 2, 7, 8, 9, 16, 17, 32, 4095, 4096, 4119, 4120, 4128, 8192,
                                     1ULL << 62, 1ULL << 63}};
    for (int late = 0; late < 2; late++) {{
        for (size_t k = 0; k < sizeof below / sizeof *below; k++) {{
            pid_t child = fork();
            if (child == 0) {{
                if (late && !test_mimoid_alloc(20u * 1024u * 1024u)) _exit(5);
                (void)test_mimoid_alloc(0 - below[k]);
                _exit(6);
            }}
            int status = 0;
            if (waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status) != 70) {{
                fprintf(stderr, "2^64 - %llu, late %d: status %d\n", (unsigned long long)below[k], late, status);
                return 6;
            }}
        }}
    }}
#else
    if (test_mimoid_alloc(0xFFFFFFFFFFFFFFF0ULL) != 0) {{ fprintf(stderr, "overflow alloc != 0\n"); return 6; }}
#endif
    if (rd64(data, OFF_ARENA_HEAD) != 0) {{ fprintf(stderr, "overflow alloc mutated ARENA_HEAD\n"); return 7; }}
    uint64_t s = test_mimoid_alloc(16);
    write_str_obj(s);
    if (test_mimoid_is_string(s) != 1) {{ fprintf(stderr, "valid s != 1\n"); return 1; }}
    if (test_mimoid_is_string(0ULL) != 0) {{ fprintf(stderr, "0 != 0\n"); return 2; }}
    if (test_mimoid_is_string(0x8000000000000000ULL) != 0) {{ fprintf(stderr, "SIGN_BIT != 0\n"); return 3; }}
    if (test_mimoid_is_string(0xFFFFFFFFFFFFFFF8ULL) != 0) {{ fprintf(stderr, "u64::MAX-7 != 0\n"); return 4; }}
    if (rd64(data, OFF_ARENA_HEAD) == 0) {{ fprintf(stderr, "ARENA_HEAD == 0\n"); return 5; }}
    return 0;
}}
"#
    );
    let out = compile_and_run_c(target, &obj_bytes, &c_src, "i3");
    assert!(
        out.status.success(),
        "adr0159_i3 failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn adr0159_i4_a3_a4_reset_heap_clears_multi_arena_and_darwin_imports() {
    // A3 & A4: inspect extern_imports across targets and modes.
    let prog = dummy_program();

    // Darwin EmitKind::Exe returns large blocks since ADR 0239: MUST import _munmap.
    let darwin_exe_opts = CompileOptions {
        emit: EmitKind::Exe,
        target: TargetTriple::Aarch64AppleDarwin,
        ..CompileOptions::default()
    };
    let darwin_exe_obj = emit_raw_obj(
        &prog,
        TargetTriple::Aarch64AppleDarwin,
        &darwin_exe_opts,
        true,
    );
    assert!(
        darwin_exe_obj.extern_imports.iter().any(|s| s == "_munmap"),
        "Darwin Exe must import _munmap, got {:?}",
        darwin_exe_obj.extern_imports
    );

    // Darwin as_exe with metering_active: MUST import _munmap.
    let mut darwin_metered_opts = CompileOptions {
        emit: EmitKind::Exe,
        target: TargetTriple::Aarch64AppleDarwin,
        ..CompileOptions::default()
    };
    darwin_metered_opts.limits.metering = MeteringMode::Aggregated;
    let darwin_metered_obj = emit_raw_obj(
        &prog,
        TargetTriple::Aarch64AppleDarwin,
        &darwin_metered_opts,
        true,
    );
    assert!(
        darwin_metered_obj
            .extern_imports
            .iter()
            .any(|s| s == "_munmap"),
        "metered Darwin Exe must import _munmap, got {:?}",
        darwin_metered_obj.extern_imports
    );

    // Windows x86_64 as_exe (Exe and SharedLib): MUST import VirtualFree.
    for (target, emit) in [
        (TargetTriple::X86_64PcWindowsGnu, EmitKind::Exe),
        (TargetTriple::X86_64PcWindowsGnu, EmitKind::SharedLib),
        (TargetTriple::X86_64PcWindowsMsvc, EmitKind::Exe),
        (TargetTriple::X86_64PcWindowsMsvc, EmitKind::SharedLib),
    ] {
        let opts = CompileOptions {
            emit,
            target,
            ..CompileOptions::default()
        };
        let obj = emit_raw_obj(&prog, target, &opts, true);
        assert!(
            obj.extern_imports.iter().any(|s| s == "VirtualFree"),
            "Windows {target:?} {emit:?} must import VirtualFree, got {:?}",
            obj.extern_imports
        );
    }

    // Linux x86_64 & aarch64 as_exe with metering_active: uses direct __NR_munmap syscall (no _munmap import).
    for target in [
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::Aarch64UnknownLinuxGnu,
    ] {
        let mut opts = CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        };
        opts.limits.metering = MeteringMode::Aggregated;
        let obj = emit_raw_obj(&prog, target, &opts, true);
        assert!(
            obj.symbols.iter().any(|s| s.name == "__mimoid_reset_heap"),
            "Linux {target:?} metered Exe must emit __mimoid_reset_heap"
        );
        assert!(
            !obj.extern_imports
                .iter()
                .any(|s| s == "munmap" || s == "_munmap"),
            "Linux {target:?} should use direct __NR_munmap syscall, got {:?}",
            obj.extern_imports
        );
    }

    // I4 runtime: allocate 2+ arenas, call __mimoid_reset_heap(), verify all 6 fields == 0,
    // then reallocate a string and verify __mimoid_is_string returns 1.
    let Some(target) = host_target() else {
        return;
    };
    let obj_bytes = export_runtime_harness_obj(target, MeteringMode::Aggregated);
    let c_src = format!(
        r#"{C_COMMON_PRELUDE}
extern void test_mimoid_reset_heap(void);

int main(void) {{
    uint8_t *data = test_mimoid_data_ptr();
    uint64_t s1 = test_mimoid_alloc(32);
    write_str_obj(s1);
    (void)test_mimoid_alloc(16u * 1024u * 1024u);
    uint64_t s2 = test_mimoid_alloc(32);
    write_str_obj(s2);
    if (test_mimoid_is_string(s1) != 1 || test_mimoid_is_string(s2) != 1) {{
        fprintf(stderr, "pre-reset is_string failed\n");
        return 1;
    }}
    // Dirty HEAP_USED and ERR so reset must explicitly clear them.
    wr64(data, OFF_HEAP_USED, 12345);
    wr64(data, OFF_ERR, 3);

    test_mimoid_reset_heap();

    if (rd64(data, OFF_HEAP_BASE) != 0) {{ fprintf(stderr, "HEAP_BASE != 0\n"); return 2; }}
    if (rd64(data, OFF_HEAP_CUR) != 0) {{ fprintf(stderr, "HEAP_CUR != 0\n"); return 3; }}
    if (rd64(data, OFF_HEAP_END) != 0) {{ fprintf(stderr, "HEAP_END != 0\n"); return 4; }}
    if (rd64(data, OFF_ARENA_HEAD) != 0) {{ fprintf(stderr, "ARENA_HEAD != 0\n"); return 5; }}
    if (rd64(data, OFF_HEAP_USED) != 0) {{ fprintf(stderr, "HEAP_USED != 0\n"); return 6; }}
    if (rd64(data, OFF_ERR) != 0) {{ fprintf(stderr, "ERR != 0\n"); return 7; }}

    uint64_t s3 = test_mimoid_alloc(32);
    write_str_obj(s3);
    if (test_mimoid_is_string(s3) != 1) {{
        fprintf(stderr, "post-reset is_string failed\n");
        return 8;
    }}
    return 0;
}}
"#
    );
    let out = compile_and_run_c(target, &obj_bytes, &c_src, "i4");
    assert!(
        out.status.success(),
        "adr0159_i4 failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
