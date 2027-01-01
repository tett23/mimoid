//! ADR 0258: a length that a value cannot hold is a failure, on every native target of the host.
#![cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]

#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;
#[path = "../../../tests/support/memory_limit.rs"]
mod memory_limit;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple, TrapMode};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const HOST: TargetTriple = if cfg!(target_os = "macos") {
    TargetTriple::Aarch64AppleDarwin
} else if cfg!(target_arch = "aarch64") {
    TargetTriple::Aarch64UnknownLinuxGnu
} else {
    TargetTriple::X86_64UnknownLinuxGnu
};

const MEMORY_MIB: u64 = 1024;

fn exported(name: &str, vreg_types: &[ValType], params: usize, insts: Vec<SsaInst>) -> SsaFunc {
    let result = vreg_types.len() - 1;
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params: (0..params).collect(),
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::MutOrHostEffect,
        ret_type: vreg_types[result],
        num_vregs: vreg_types.len(),
        vreg_types: vreg_types.to_vec(),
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

/// `make_array n` of elements that are not zero, `make_bytes n`, and `append a b`.
fn module() -> SsaProgram {
    use ValType::{Bytes, HeapPtr, Scalar};
    let make_array = vec![
        SsaInst::ConstInt { dst: 1, val: 7 },
        SsaInst::BinOp {
            dst: 2,
            op: PrimOp::ArrayNew,
            kind: IntKind::Unresolved,
            lhs: 0,
            rhs: 1,
        },
    ];
    let make_bytes = vec![SsaInst::UnOp {
        dst: 1,
        op: PrimOp::BytesNew,
        kind: IntKind::Unresolved,
        arg: 0,
    }];
    let append = vec![SsaInst::BinOp {
        dst: 2,
        op: PrimOp::Append,
        kind: IntKind::Unresolved,
        lhs: 0,
        rhs: 1,
    }];
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            exported("make_array", &[Scalar, Scalar, HeapPtr], 1, make_array),
            exported("make_bytes", &[Scalar, Bytes], 1, make_bytes),
            exported("append", &[HeapPtr; 3], 2, append),
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

fn options(target: TargetTriple) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    }
}

/// Failures come back as errors, with at most `heap_limit` bytes in use.
fn returning_errors(mut opts: CompileOptions, heap_limit: Option<u64>) -> CompileOptions {
    opts.limits.heap_limit_bytes = heap_limit;
    opts.limits.metering = MeteringMode::Exact;
    opts.limits.trap_mode = TrapMode::StructuredError;
    opts
}

/// The C harness linked with the library, in a directory that is removed at the end.
struct Harness {
    dir: PathBuf,
}

impl Harness {
    fn new(tag: &str, opts: &CompileOptions) -> Self {
        let dir = std::env::temp_dir().join(format!("mimoid_adr0258_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let lib = emit_native_with_options(&module(), opts, &AbiManifest::default()).expect("emit");
        fs::write(dir.join("libmod.a"), lib).expect("write library");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/adr0258.c");
        let out = Command::new("cc")
            .args(["-O1", "-pthread"])
            .arg(source)
            .arg(dir.join("libmod.a"))
            .arg("-o")
            .arg(dir.join("harness"))
            .output()
            .expect("run cc");
        assert!(out.status.success(), "{tag}: {out:?}");
        Self { dir }
    }

    fn check(&self, mode: &str, length: i64, want: &str) {
        let mut cmd = memory_limit::command(self.dir.join("harness"), MEMORY_MIB);
        let out = busy_exe::output(cmd.args([mode, &length.to_string()]));
        assert!(
            out.status.success() && out.stdout == format!("{want}\n").as_bytes(),
            "{mode} {length}: {out:?}"
        );
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn adr0258_i1_i2_unrepresentable_lengths_are_refused() {
    let array = [
        -1,
        i64::MIN,
        1 << 32,
        1 << 60,
        (1 << 61) - 1,
        1 << 61,
        (1 << 61) + 4,
        i64::MAX,
    ];
    let bytes = [-1, i64::MIN, 1 << 32, i64::MAX];
    let mut threads = options(HOST);
    threads.concurrency = ConcurrencyMode::MultiThread;
    let configurations = [
        ("trap", options(HOST)),
        ("error", returning_errors(options(HOST), None)),
        ("threads", threads),
    ];
    for (tag, opts) in configurations {
        let harness = Harness::new(tag, &opts);
        for n in array {
            harness.check("array", n, "refused");
        }
        for n in bytes {
            harness.check("bytes", n, "refused");
        }
    }
}

#[test]
fn adr0258_i3_small_lengths_are_kept() {
    let harness = Harness::new("kept", &options(HOST));
    for n in [0, 1, 31, 8190] {
        harness.check("kept", n, "kept");
    }
}

#[test]
fn adr0258_i4_append_reports_a_failed_allocation() {
    let opts = returning_errors(options(HOST), Some(2000));
    Harness::new("append", &opts).check("append", 1000, "refused");
}

/// The sum of the lengths does not fit in 32 bits only with more than 4 GiB of text, so this looks
/// at the instructions: the refused size is a constant between the sum and the allocation.
#[test]
fn adr0258_i4_append_checks_the_length() {
    // `movk x0, #0x8000, lsl #48` and `movabs $0x8000000000000000, %rdi`.
    let arm: &[u8] = &0xF2F0_0000_u32.to_le_bytes();
    let x64: &[u8] = &[0x48, 0xBF, 0, 0, 0, 0, 0, 0, 0, 0x80];
    let only_append = || {
        let mut program = module();
        program.funcs.retain(|f| f.name == "append");
        program
    };
    for (target, refused_size) in [
        (TargetTriple::Aarch64AppleDarwin, arm),
        (TargetTriple::X86_64UnknownLinuxGnu, x64),
    ] {
        let count = |program: &SsaProgram| {
            emit_native_with_options(program, &options(target), &AbiManifest::default())
                .expect("emit")
                .windows(refused_size.len())
                .filter(|w| *w == refused_size)
                .count()
        };
        let without = SsaProgram {
            funcs: vec![],
            ..only_append()
        };
        assert!(
            count(&only_append()) > count(&without),
            "{target:?}: {} and {}",
            count(&only_append()),
            count(&without)
        );
    }
}
