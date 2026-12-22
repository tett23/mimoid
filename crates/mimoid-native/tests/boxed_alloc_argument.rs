//! The size of a cell reaches `__mimoid_alloc` in the first argument register of the target.
//!
//! Windows x64 passes it in `rcx`. `BoxInt`, `BoxF64`, and `AllocReuse` used to pass it in
//! `rdi`, so the allocator took whatever `rcx` held as the size.

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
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

fn write_synced(path: &Path, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .expect("create file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
    drop(file);
}

fn run_exe_with_retry(exe: &Path) -> Output {
    let mut attempts = 0usize;
    loop {
        match Command::new(exe).output() {
            Ok(out) => return out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(err) => panic!("run compiled test harness {exe:?}: {err:?}"),
        }
    }
}

/// Links `obj_bytes` with `c_src`, runs it with the default stack, and returns trimmed stdout.
fn compile_and_run_c(obj_bytes: &[u8], c_src: &str, tag: &str) -> String {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_boxed_alloc_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let art_path = dir.join(if cfg!(windows) { "mod.lib" } else { "libmod.a" });
    let c_path = dir.join("harness.c");
    let exe_path = dir.join(if cfg!(windows) {
        "harness.exe"
    } else {
        "harness"
    });
    write_synced(&art_path, obj_bytes);
    write_synced(&c_path, c_src.as_bytes());

    let cc_out = if cfg!(all(target_os = "windows", target_env = "msvc")) {
        if let Some(cl) = find_tool("cl") {
            let mut cmd = Command::new(cl);
            cmd.current_dir(&dir)
                .arg("/nologo")
                .arg("/O2")
                .arg(format!("/Fe:{}", exe_path.display()))
                .arg(&c_path)
                .arg(&art_path)
                .arg("kernel32.lib");
            cmd.output().expect("invoke cl.exe")
        } else if let Some(clang) = find_tool("clang") {
            Command::new(clang)
                .arg("-O2")
                .arg(&c_path)
                .arg(&art_path)
                .arg("-lkernel32")
                .arg("-o")
                .arg(&exe_path)
                .output()
                .expect("invoke clang")
        } else {
            panic!("neither cl.exe nor clang found");
        }
    } else {
        let compiler = find_tool("cc")
            .or_else(|| find_tool("clang"))
            .or_else(|| find_tool("gcc"))
            .expect("no C compiler found");
        let mut cmd = Command::new(compiler);
        cmd.arg("-O2").arg("-pthread").arg(&c_path).arg(&art_path);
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
    let out = run_exe_with_retry(&exe_path);
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "native harness failed ({tag}): status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// An exported function with one block. The virtual registers have the types `types`, and the
/// first `n_params` are the parameters.
fn func(
    name: &str,
    n_params: usize,
    types: Vec<ValType>,
    insts: Vec<SsaInst>,
    result: usize,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params: (0..n_params).collect(),
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs: types.len(),
        vreg_types: types,
        step_func: None,
        returns_bounce: false,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts,
            term: SsaTerm::Return { val: result },
        }],
    }
}

fn program() -> SsaProgram {
    let box_int = func(
        "box_int",
        1,
        vec![ValType::Scalar, ValType::Unknown],
        vec![SsaInst::BoxInt { dst: 1, src: 0 }],
        1,
    );
    let box_f64 = func(
        "box_f64",
        1,
        vec![ValType::Float64, ValType::Unknown],
        vec![SsaInst::BoxF64 { dst: 1, src: 0 }],
        1,
    );
    let rebuild = func(
        "rebuild",
        2,
        vec![
            ValType::HeapPtr,
            ValType::Unknown,
            ValType::Unknown,
            ValType::HeapPtr,
        ],
        vec![
            SsaInst::DropReuse {
                dst_token: 2,
                src: 0,
                arity: 2,
            },
            SsaInst::AllocReuse {
                dst: 3,
                token: 2,
                tag: 9,
                fields: vec![1, 1],
                guaranteed_unique: false,
            },
        ],
        3,
    );
    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![box_int, box_f64, rebuild],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

fn emit(target: TargetTriple, emit: EmitKind) -> Vec<u8> {
    let opts = CompileOptions {
        target,
        emit,
        ..CompileOptions::default()
    };
    emit_native_with_options(&program(), &opts, &AbiManifest::default()).expect("emit")
}

fn count(code: &[u8], pattern: &[u8]) -> usize {
    code.windows(pattern.len())
        .filter(|w| *w == pattern)
        .count()
}

#[test]
fn windows_allocation_size_is_in_rcx() {
    // `mov <reg>, <size>; call`, where `C1` is `rcx` and `C7` is `rdi`.
    let size_then_call = |reg: u8, size: u8| [0x48, 0xC7, reg, size, 0, 0, 0, 0xE8];
    for target in [
        TargetTriple::X86_64PcWindowsMsvc,
        TargetTriple::X86_64PcWindowsGnu,
    ] {
        let code = emit(target, EmitKind::Obj);
        // 24 bytes for a boxed number, and 32 for a constructor with two fields.
        let calls = |reg| [24, 32].map(|size| count(&code, &size_then_call(reg, size)));
        assert_eq!(calls(0xC1), [2, 1], "{}", target.as_str());
        assert_eq!(calls(0xC7), [0, 0], "{}", target.as_str());
    }
}

const HARNESS: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef struct { int32_t rc; uint32_t tag, len, mask; int64_t f[2]; } Cell;

extern Cell *box_int(int64_t);
extern Cell *box_f64(int64_t);
extern Cell *rebuild(Cell *, int64_t);

static int check(const char *what, int i, Cell *c, int64_t want) {
    if (!c) { printf("%s %d: not allocated\n", what, i); return 1; }
    if (c->rc != 1 || c->f[0] != want) {
        printf("%s %d: rc=%d value=%lld\n", what, i, (int)c->rc, (long long)c->f[0]);
        return 1;
    }
    return 0;
}

int main(void) {
    /* Doubled, INT64_MIN is 0, and the others are too large to allocate. */
    int64_t ints[4] = {INT64_MIN, INT64_MIN + 2, INT64_MAX, INT64_C(1) << 62};
    double floats[4] = {1.5, -2.25, 0.0, 1e300};
    int64_t bits[4];
    static Cell shared[4];
    Cell *a[4], *b[4], *c[4];
    int i, bad = 0;
    memcpy(bits, floats, sizeof bits);
    for (i = 0; i < 4; i++) {
        shared[i].rc = 2; shared[i].tag = 9; shared[i].len = 2;
        a[i] = box_int(ints[i]);
        b[i] = box_f64(bits[i]);
        c[i] = rebuild(&shared[i], 2 * i + 1);
    }
    /* Read after every allocation, so that a cell which is too small shows the header of the
       next one in place of its value. */
    for (i = 0; i < 4; i++) {
        bad |= check("BoxInt", i, a[i], ints[i]);
        bad |= check("BoxF64", i, b[i], bits[i]);
        bad |= check("AllocReuse", i, c[i], 2 * i + 1);
        if (c[i] && c[i]->f[1] != 2 * i + 1) { printf("AllocReuse %d: second field\n", i); bad = 1; }
    }
    if (!bad) printf("ok\n");
    return 0;
}
"#;

#[test]
fn boxed_values_survive_later_allocations() {
    let Some(target) = host_target() else {
        return;
    };
    let lib = emit(target, EmitKind::StaticLib);
    assert_eq!(compile_and_run_c(&lib, HARNESS, "run"), "ok");
}
