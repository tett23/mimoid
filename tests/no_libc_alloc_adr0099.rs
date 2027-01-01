use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
use mimoid::mcore::Purity;
use mimoid::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid::native::aarch64::emit_aarch64_program_with_options;
use mimoid::native::x86_64::emit_x86_64_program_with_options;
use mimoid::native::{NativeOsKind, RelocTarget};
use mimoid::{CompileOptions, EmitKind, TargetTriple, ValType, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0099_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn ensure_mimoid_link_bin() -> PathBuf {
    static LINK_BIN: OnceLock<PathBuf> = OnceLock::new();
    LINK_BIN
        .get_or_init(|| {
            let root = repo_root();
            let manifest = root.join("linker/Cargo.toml");
            let out = Command::new("cargo")
                .arg("build")
                .arg("--manifest-path")
                .arg(&manifest)
                .arg("--locked")
                .output()
                .expect("spawn cargo build for linker");
            assert!(
                out.status.success(),
                "cargo build linker failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let target_dir = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("linker/target"));
            let bin_name = if cfg!(windows) {
                "mimoid-link.exe"
            } else {
                "mimoid-link"
            };
            let bin = target_dir.join("debug").join(bin_name);
            assert!(bin.is_file(), "missing mimoid-link at {}", bin.display());
            bin
        })
        .clone()
}

fn parse_elf64_symbols(elf: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
    assert!(elf.len() >= 64 && &elf[0..4] == b"\x7fELF", "not an ELF");
    assert_eq!(elf[4], 2, "expected ELFCLASS64");
    let e_shoff = u64::from_le_bytes(elf[40..48].try_into().unwrap()) as usize;
    let e_shentsize = u16::from_le_bytes(elf[58..60].try_into().unwrap()) as usize;
    let e_shnum = u16::from_le_bytes(elf[60..62].try_into().unwrap()) as usize;

    let mut defined = BTreeSet::new();
    let mut undefined = BTreeSet::new();

    for i in 0..e_shnum {
        let sh = e_shoff + i * e_shentsize;
        let sh_type = u32::from_le_bytes(elf[sh + 4..sh + 8].try_into().unwrap());
        if sh_type == 2 {
            // SHT_SYMTAB
            let sh_offset = u64::from_le_bytes(elf[sh + 24..sh + 32].try_into().unwrap()) as usize;
            let sh_size = u64::from_le_bytes(elf[sh + 32..sh + 40].try_into().unwrap()) as usize;
            let sh_link = u32::from_le_bytes(elf[sh + 40..sh + 44].try_into().unwrap()) as usize;
            let sh_entsize = u64::from_le_bytes(elf[sh + 56..sh + 64].try_into().unwrap()) as usize;

            let str_sh = e_shoff + sh_link * e_shentsize;
            let str_off =
                u64::from_le_bytes(elf[str_sh + 24..str_sh + 32].try_into().unwrap()) as usize;
            let str_size =
                u64::from_le_bytes(elf[str_sh + 32..str_sh + 40].try_into().unwrap()) as usize;
            let strtab = &elf[str_off..str_off + str_size];

            let count = sh_size / sh_entsize;
            for j in 0..count {
                let sym = sh_offset + j * sh_entsize;
                let st_name = u32::from_le_bytes(elf[sym..sym + 4].try_into().unwrap()) as usize;
                let st_shndx = u16::from_le_bytes(elf[sym + 6..sym + 8].try_into().unwrap());
                if st_name == 0 || st_name >= strtab.len() {
                    continue;
                }
                let end = strtab[st_name..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|p| st_name + p)
                    .unwrap_or(strtab.len());
                let name = String::from_utf8_lossy(&strtab[st_name..end]).into_owned();
                if name.is_empty() {
                    continue;
                }
                if st_shndx == 0 {
                    undefined.insert(name);
                } else {
                    defined.insert(name);
                }
            }
        }
    }
    (defined, undefined)
}

fn parse_ar_elf_symbols(ar: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
    assert!(ar.starts_with(b"!<arch>\n"), "not an ar archive");
    let mut pos = 8usize;
    let mut defined = BTreeSet::new();
    let mut undefined = BTreeSet::new();
    while pos + 60 <= ar.len() {
        let header = &ar[pos..pos + 60];
        let name = std::str::from_utf8(&header[0..16]).unwrap_or("").trim();
        let size_str = std::str::from_utf8(&header[48..58]).unwrap_or("0").trim();
        let size = size_str.parse::<usize>().unwrap_or(0);
        pos += 60;
        if pos + size > ar.len() {
            break;
        }
        let member = &ar[pos..pos + size];
        if name != "/" && name != "//" && name != "__.SYMDEF" && member.starts_with(b"\x7fELF") {
            let (d, u) = parse_elf64_symbols(member);
            defined.extend(d);
            undefined.extend(u);
        }
        pos += size;
        if pos % 2 == 1 {
            pos += 1;
        }
    }
    (defined, undefined)
}

fn sample_alloc_ssa_program() -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "alloc_echo".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![
                    SsaInst::AllocCon {
                        dst: 1,
                        tag: 1,
                        fields: vec![0],
                        is_local: false,
                    },
                    SsaInst::Drop { src: 1 },
                    SsaInst::AllocCon {
                        dst: 2,
                        tag: 1,
                        fields: vec![0],
                        is_local: false,
                    },
                ],
                term: SsaTerm::Return { val: 2 },
            }],
            num_vregs: 3,
            vreg_types: vec![ValType::Scalar, ValType::HeapPtr, ValType::HeapPtr],
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

fn echo_bytes_frontend_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![FrontendCtor {
            name: "_Tuple2".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Bytes],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "echoBytes".to_owned(),
            is_pub: true,
            params: vec!["bs".to_owned()],
            param_types: vec![FrontendValType::Bytes],
            ret_type: FrontendValType::HeapPtr,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::MakeCon {
                tag: 1,
                ctor_name: "_Tuple2".to_owned(),
                fields: vec![
                    FrontendExpr::Prim {
                        op: PrimOp::BytesLen,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("bs".to_owned())],
                    },
                    FrontendExpr::Var("bs".to_owned()),
                ],
            },
        }],
    }
}

#[test]
fn adr0099_i1_linux_obj_and_staticlib_omit_calloc_and_free_imports() {
    let prog = sample_alloc_ssa_program();
    let module = echo_bytes_frontend_module();

    // 1. Check NativeObject extern_imports & relocs for Linux targets
    for os in [NativeOsKind::LinuxGnu, NativeOsKind::LinuxMusl] {
        for emit in [EmitKind::Obj, EmitKind::StaticLib] {
            let opts = CompileOptions {
                emit,
                ..CompileOptions::default()
            };
            let x64 = emit_x86_64_program_with_options(&prog, os, &opts, false).unwrap();
            assert!(
                !x64.extern_imports
                    .iter()
                    .any(|s| s == "calloc" || s == "free"),
                "x86_64 {os:?} {emit:?} must not import calloc/free: {:?}",
                x64.extern_imports
            );
            assert!(
                !x64.relocs.iter().any(|r| {
                    matches!(&r.target, RelocTarget::Func(n) if n == "calloc" || n == "free")
                }),
                "x86_64 {os:?} {emit:?} must not relocate calloc/free"
            );

            let arm = emit_aarch64_program_with_options(&prog, os, &opts, false).unwrap();
            assert!(
                !arm.extern_imports
                    .iter()
                    .any(|s| s == "calloc" || s == "free"),
                "aarch64 {os:?} {emit:?} must not import calloc/free: {:?}",
                arm.extern_imports
            );
            assert!(
                !arm.relocs.iter().any(|r| {
                    matches!(&r.target, RelocTarget::Func(n) if n == "calloc" || n == "free")
                }),
                "aarch64 {os:?} {emit:?} must not relocate calloc/free"
            );
        }
    }

    // 2. Check ELF symbol tables of emitted .o and .a for all 3 Linux targets
    for target in [
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
        TargetTriple::Aarch64UnknownLinuxGnu,
    ] {
        let obj_opts = CompileOptions {
            target,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        };
        let obj_out = compile_frontend_core(&module, &obj_opts).expect("compile obj");
        let (_, obj_undef) = parse_elf64_symbols(&obj_out.artifact);
        assert!(
            !obj_undef.contains("calloc") && !obj_undef.contains("free"),
            "{target:?} Obj must not have undefined calloc/free: {obj_undef:?}"
        );

        let lib_opts = CompileOptions {
            target,
            emit: EmitKind::StaticLib,
            ..CompileOptions::default()
        };
        let lib_out = compile_frontend_core(&module, &lib_opts).expect("compile staticlib");
        let (_, lib_undef) = parse_ar_elf_symbols(&lib_out.artifact);
        assert!(
            !lib_undef.contains("calloc") && !lib_undef.contains("free"),
            "{target:?} StaticLib must not have undefined calloc/free: {lib_undef:?}"
        );
    }

    // 3. Per ADR 0106, Darwin Obj & StaticLib also omit _calloc/_free and import _mmap/_munmap
    for emit in [EmitKind::Obj, EmitKind::StaticLib] {
        let opts = CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit,
            ..CompileOptions::default()
        };
        let darwin =
            emit_aarch64_program_with_options(&prog, NativeOsKind::Darwin, &opts, false).unwrap();
        assert!(
            !darwin
                .extern_imports
                .iter()
                .any(|s| s == "_calloc" || s == "_free"),
            "Darwin {emit:?} must not import _calloc/_free: {:?}",
            darwin.extern_imports
        );
        assert!(
            darwin.extern_imports.iter().any(|s| s == "_mmap")
                && darwin.extern_imports.iter().any(|s| s == "_munmap"),
            "Darwin {emit:?} must import _mmap/_munmap: {:?}",
            darwin.extern_imports
        );
    }

    // 4. mimoid-link succeeds without --defsym=calloc=0 / --defsym=free=0
    let link_bin = ensure_mimoid_link_bin();
    for (target, target_str) in [
        (
            TargetTriple::X86_64UnknownLinuxMusl,
            "x86_64-unknown-linux-musl",
        ),
        (
            TargetTriple::Aarch64UnknownLinuxGnu,
            "aarch64-unknown-linux-gnu",
        ),
    ] {
        let obj_opts = CompileOptions {
            target,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        };
        let obj_out = compile_frontend_core(&module, &obj_opts).expect("compile obj");
        let obj_path = temp_file(&format!("i1_{target_str}.o"));
        let elf_path = temp_file(&format!("i1_{target_str}.elf"));
        fs::write(&obj_path, &obj_out.artifact).expect("write obj");

        let res = Command::new(&link_bin)
            .args([
                "--target",
                target_str,
                "-o",
                elf_path.to_str().unwrap(),
                obj_path.to_str().unwrap(),
                "--linker-arg",
                "-e",
                "--linker-arg",
                "echoBytes",
            ])
            .output()
            .expect("run mimoid-link");
        let _ = fs::remove_file(&obj_path);
        let _ = fs::remove_file(&elf_path);
        assert!(
            res.status.success(),
            "mimoid-link {target_str} without --defsym failed: {}",
            String::from_utf8_lossy(&res.stderr)
        );
    }
}

#[test]
fn adr0099_i2_linux_self_contained_alloc_and_drop_boundaries() {
    let prog = sample_alloc_ssa_program();
    let opts = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };

    // Verify x86_64 Linux StaticLib emits syscall (0x0F 0x05) for __NR_mmap / __NR_munmap and no calloc/free
    let x64 = emit_x86_64_program_with_options(&prog, NativeOsKind::LinuxMusl, &opts, false)
        .expect("emit x86_64 staticlib");
    assert!(
        x64.text.windows(2).any(|w| w == [0x0F, 0x05]),
        "x86_64 Linux StaticLib must emit syscall instruction for __NR_mmap/__NR_munmap"
    );
    assert!(
        !x64.extern_imports
            .iter()
            .any(|s| s == "calloc" || s == "free")
    );

    // Verify aarch64 Linux StaticLib emits svc #0 (0xD400_0001u32 LE) and no calloc/free
    let arm = emit_aarch64_program_with_options(&prog, NativeOsKind::LinuxGnu, &opts, false)
        .expect("emit aarch64 staticlib");
    let svc_le = 0xD400_0001u32.to_le_bytes();
    assert!(
        arm.text.as_chunks::<4>().0.contains(&svc_le),
        "aarch64 Linux StaticLib must emit svc #0 for __NR_mmap/__NR_munmap"
    );
    assert!(
        !arm.extern_imports
            .iter()
            .any(|s| s == "calloc" || s == "free")
    );

    #[cfg(target_os = "linux")]
    {
        linux_exec_alloc_drop_boundaries();
    }
}

#[test]
fn adr0099_i3_linux_staticlib_ten_thousand_calls_heap_bounded() {
    let module = echo_bytes_frontend_module();
    let opts = CompileOptions {
        target: TargetTriple::X86_64UnknownLinuxMusl,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &opts).expect("compile x86_64 linux staticlib");
    let (defined, undefined) = parse_ar_elf_symbols(&out.artifact);
    assert!(!undefined.contains("calloc") && !undefined.contains("free"));
    assert!(defined.contains("__mimoid_alloc"));
    assert!(defined.contains("__mimoid_drop"));
    assert!(defined.contains("__mimoid_heap_in_use"));
    assert!(defined.contains("__mimoid_reset_heap"));

    #[cfg(target_os = "linux")]
    {
        linux_exec_ten_thousand_calls_heap_bounded();
    }
}

#[test]
fn adr0099_a1_a2_no_libc_static_link_and_roundtrip() {
    let module = echo_bytes_frontend_module();
    let link_bin = ensure_mimoid_link_bin();
    for (target, target_str) in [
        (
            TargetTriple::X86_64UnknownLinuxGnu,
            "x86_64-unknown-linux-gnu",
        ),
        (
            TargetTriple::X86_64UnknownLinuxMusl,
            "x86_64-unknown-linux-musl",
        ),
        (
            TargetTriple::Aarch64UnknownLinuxGnu,
            "aarch64-unknown-linux-gnu",
        ),
    ] {
        let obj_opts = CompileOptions {
            target,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        };
        let obj_out = compile_frontend_core(&module, &obj_opts).expect("compile obj");
        let (_, undef) = parse_elf64_symbols(&obj_out.artifact);
        assert!(
            !undef.contains("calloc") && !undef.contains("free"),
            "{target_str} Obj has undefined calloc/free: {undef:?}"
        );

        let obj_path = temp_file(&format!("a1_{target_str}.o"));
        let elf_path = temp_file(&format!("a1_{target_str}.elf"));
        fs::write(&obj_path, &obj_out.artifact).expect("write obj");

        let res = Command::new(&link_bin)
            .args([
                "--target",
                target_str,
                "-o",
                elf_path.to_str().unwrap(),
                obj_path.to_str().unwrap(),
                "--linker-arg",
                "-e",
                "--linker-arg",
                "echoBytes",
            ])
            .output()
            .expect("run mimoid-link");
        let _ = fs::remove_file(&obj_path);
        let _ = fs::remove_file(&elf_path);
        assert!(
            res.status.success(),
            "A1 static link failed for {target_str}: {}",
            String::from_utf8_lossy(&res.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    {
        linux_exec_alloc_drop_boundaries();
        linux_exec_ten_thousand_calls_heap_bounded();
    }
}

#[cfg(target_os = "linux")]
fn host_linux_target() -> TargetTriple {
    #[cfg(target_arch = "x86_64")]
    {
        TargetTriple::X86_64UnknownLinuxGnu
    }
    #[cfg(target_arch = "aarch64")]
    {
        TargetTriple::Aarch64UnknownLinuxGnu
    }
}

#[cfg(target_os = "linux")]
fn compile_and_run_c_with_staticlib(lib_bytes: &[u8], c_src: &str, tag: &str) -> String {
    let lib_path = temp_file(&format!("{tag}.a"));
    let c_path = temp_file(&format!("{tag}.c"));
    let bin_path = temp_file(&format!("{tag}.bin"));
    fs::write(&lib_path, lib_bytes).expect("write staticlib");
    fs::write(&c_path, c_src).expect("write c harness");

    let cc_out = Command::new("cc")
        .args([
            "-O2",
            c_path.to_str().unwrap(),
            lib_path.to_str().unwrap(),
            "-o",
            bin_path.to_str().unwrap(),
        ])
        .output()
        .expect("run cc");
    assert!(
        cc_out.status.success(),
        "cc failed for {tag}:\n{}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let run_out = Command::new(&bin_path).output().expect("run harness");
    let _ = fs::remove_file(&lib_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&bin_path);
    assert!(
        run_out.status.success(),
        "harness {tag} failed ({:?}):\nstdout: {}\nstderr: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

#[cfg(target_os = "linux")]
fn linux_exec_alloc_drop_boundaries() {
    let module = echo_bytes_frontend_module();
    let opts = CompileOptions {
        target: host_linux_target(),
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &opts).expect("compile host linux staticlib");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern uint8_t* __mimoid_alloc(uint64_t size);
extern void __mimoid_drop(void* ptr);
extern uint64_t __mimoid_heap_in_use(void);
extern void __mimoid_reset_heap(void);

static void write_rc1(uint8_t* p) {
    *(int32_t*)(p + 0) = 1;
    *(int32_t*)(p + 4) = 1;
    *(int32_t*)(p + 8) = 0;
    *(int32_t*)(p + 12) = 0;
}

int main(void) {
    // 1. 0-byte alloc -> 16B bin, zero-initialized, 8-byte aligned
    uint8_t* p0 = __mimoid_alloc(0);
    if (!p0 || ((uintptr_t)p0 & 7) != 0) { fprintf(stderr, "p0 bad\n"); return 1; }
    for (int i = 0; i < 16; i++) if (p0[i] != 0) { fprintf(stderr, "p0 not zero\n"); return 2; }
    write_rc1(p0);
    __mimoid_drop(p0);
    if (__mimoid_heap_in_use() != 0) { fprintf(stderr, "used after p0 drop: %llu\n", (unsigned long long)__mimoid_heap_in_use()); return 3; }

    // 2. 256B bin reuse and zero-initialization
    uint8_t* p256a = __mimoid_alloc(256);
    if (!p256a || ((uintptr_t)p256a & 7) != 0) return 4;
    for (int i = 0; i < 256; i++) p256a[i] = 0xAA;
    write_rc1(p256a);
    __mimoid_drop(p256a);
    uint8_t* p256b = __mimoid_alloc(256);
    if (p256b != p256a) { fprintf(stderr, "256B freelist did not reuse\n"); return 5; }
    for (int i = 0; i < 256; i++) if (p256b[i] != 0) { fprintf(stderr, "p256b not zeroed\n"); return 6; }
    write_rc1(p256b);
    __mimoid_drop(p256b);
    if (__mimoid_heap_in_use() != 0) return 7;

    // 3. 264B in its 320B size class (ADR 0222) and 1 MiB dedicated mmap/munmap
    uint8_t* p264 = __mimoid_alloc(264);
    if (!p264 || ((uintptr_t)p264 & 7) != 0) return 8;
    if (__mimoid_heap_in_use() != 320) return 9;
    write_rc1(p264);
    __mimoid_drop(p264);
    if (__mimoid_heap_in_use() != 0) return 10;

    uint8_t* p1m = __mimoid_alloc(1024 * 1024);
    if (!p1m || ((uintptr_t)p1m & 7) != 0) return 11;
    p1m[1024 * 1024 - 1] = 0x55;
    write_rc1(p1m);
    __mimoid_drop(p1m);
    if (__mimoid_heap_in_use() != 0) return 12;

    // 4. Consume >16 MiB across multiple arenas, then reset_heap and alloc again
    for (int i = 0; i < 70000; i++) {
        uint8_t* p = __mimoid_alloc(256);
        if (!p) return 13;
    }
    __mimoid_reset_heap();
    if (__mimoid_heap_in_use() != 0) return 14;
    uint8_t* after_reset = __mimoid_alloc(64);
    if (!after_reset) return 15;
    for (int i = 0; i < 64; i++) if (after_reset[i] != 0) return 16;
    printf("OK\n");
    return 0;
}
"#;
    let stdout = compile_and_run_c_with_staticlib(&out.artifact, c_src, "i2_boundaries");
    assert_eq!(stdout.trim(), "OK");
}

#[cfg(target_os = "linux")]
fn linux_exec_ten_thousand_calls_heap_bounded() {
    let module = echo_bytes_frontend_module();
    let opts = CompileOptions {
        target: host_linux_target(),
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &opts).expect("compile host linux staticlib");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void* __mimoid_alloc(uint64_t size);
extern void __mimoid_drop(void* ptr);
extern uint64_t __mimoid_heap_in_use(void);
extern void* echoBytes(void* bs);

static void* make_bytes(const uint8_t* data, uint64_t len) {
    uint64_t aligned = (len + 7) & ~7ULL;
    uint8_t* p = (uint8_t*)__mimoid_alloc(16 + aligned);
    uint32_t* hdr = (uint32_t*)p;
    hdr[0] = 1u;
    hdr[1] = 0x42415252u; // TAG_BYTEARRAY
    hdr[2] = (uint32_t)len;
    hdr[3] = 0u;
    if (len > 0) memcpy(p + 16, data, len);
    return p;
}

static int check_echo_tuple(uint8_t* tup, uint64_t expected_len, const uint8_t* expected_data) {
    int64_t raw_len = ((int64_t*)tup)[2];
    int64_t ret_len = (raw_len & 1) ? (raw_len >> 1) : raw_len;
    if ((uint64_t)ret_len != expected_len) return 1;
    uint8_t* bp = (uint8_t*)(((uint64_t*)tup)[3]);
    uint32_t* bh = (uint32_t*)bp;
    if (bh[1] != 0x42415252u || bh[2] != (uint32_t)expected_len) return 2;
    if (expected_len > 0 && memcmp(bp + 16, expected_data, expected_len) != 0) return 3;
    return 0;
}

int main(void) {
    const uint8_t sample[] = "hello-adr0099-perceus";
    uint64_t after_first = 0;
    for (int i = 0; i < 10000; i++) {
        void* arg = make_bytes(sample, sizeof(sample) - 1);
        void* res = echoBytes(arg);
        __mimoid_drop(res);
        if (i == 0) after_first = __mimoid_heap_in_use();
    }
    uint64_t after_10k = __mimoid_heap_in_use();
    uint64_t delta = after_10k > after_first ? (after_10k - after_first) : 0;
    if (delta >= 4096) {
        fprintf(stderr, "heap grew: first=%llu 10k=%llu\n",
            (unsigned long long)after_first, (unsigned long long)after_10k);
        return 1;
    }
    // Also test 0-byte and 1 MiB echoBytes roundtrip
    void* z_in = make_bytes((const uint8_t*)"", 0);
    uint8_t* z_out = (uint8_t*)echoBytes(z_in);
    if (check_echo_tuple(z_out, 0, (const uint8_t*)"") != 0) return 2;
    __mimoid_drop(z_out);

    uint8_t* big_buf = (uint8_t*)malloc(1024 * 1024);
    if (!big_buf) return 3;
    memset(big_buf, 0x11, 1024 * 1024);
    big_buf[0] = 0x42;
    big_buf[1024 * 1024 - 1] = 0x99;
    void* big_in = make_bytes(big_buf, 1024 * 1024);
    uint8_t* big_out = (uint8_t*)echoBytes(big_in);
    if (check_echo_tuple(big_out, 1024 * 1024, big_buf) != 0) return 4;
    __mimoid_drop(big_out);
    free(big_buf);
    printf("OK delta=%llu\n", (unsigned long long)delta);
    return 0;
}
"#;
    let stdout = compile_and_run_c_with_staticlib(&out.artifact, c_src, "i3_10k");
    assert!(stdout.starts_with("OK"), "unexpected stdout: {stdout}");
}
