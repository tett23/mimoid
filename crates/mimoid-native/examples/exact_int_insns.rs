//! Prints the instructions of each row of `instruction_rows`, or of the named row, for
//! `bin/exact-int-insns` (ADR 0185 A3 and A4). Runs on aarch64 macOS only.

#[path = "../../mimoid-ir/tests/support/adr0185_cases.rs"]
mod cases;

use cases::{instruction_rows, library, lower};
use mimoid_ir::frontend_ir::FrontendFunc;
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::path::Path;
use std::process::Command;
use std::{env, fs, process};

/// Prints the median of five measurements of one repetition. The count includes the instructions
/// of the kernel. The first repetition, which also makes the operands, is subtracted.
const HARNESS: &str = r#"
#include <libproc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
extern int64_t lib_run(int64_t);
static uint64_t instructions(void) {
    struct rusage_info_v4 info;
    if (proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&info) != 0) exit(1);
    return info.ri_instructions;
}
static uint64_t cost(int64_t n) {
    uint64_t start = instructions();
    lib_run(n);
    return instructions() - start;
}
static int order(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}
int main(void) {
    uint64_t each[5];
    for (int i = 0; i < 5; i++) {
        uint64_t once = cost(1);
        each[i] = (cost(REPETITIONS) - once) / (REPETITIONS - 1);
    }
    qsort(each, 5, sizeof *each, order);
    printf("%llu\n", (unsigned long long)each[2]);
    return 0;
}
"#;

fn measure(dir: &Path, repetitions: u32, funcs: Vec<FrontendFunc>) -> String {
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let ssa = lower(&library(funcs), &opts);
    let abi = AbiManifest::from_ssa(&ssa);
    let lib = emit_native_with_options(&ssa, &opts, &abi).expect("emit native");
    fs::write(dir.join("row.a"), lib).expect("write the library");
    let harness = HARNESS.replace("REPETITIONS", &repetitions.to_string());
    fs::write(dir.join("row.c"), harness).expect("write the harness");
    let status = Command::new("cc")
        .args(["-O1", "row.c", "row.a", "-o", "row"])
        .current_dir(dir)
        .status()
        .expect("run cc");
    assert!(status.success(), "cc: {status}");
    let out = Command::new(dir.join("row")).output().expect("run the row");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn main() {
    let only = env::args().nth(1);
    let dir = env::temp_dir().join(format!("mimoid_exact_int_insns_{}", process::id()));
    fs::create_dir_all(&dir).expect("create the directory");
    for (name, repetitions, funcs) in instruction_rows() {
        if only.as_deref().is_none_or(|only| only == name) {
            println!("{name}={}", measure(&dir, repetitions, funcs));
        }
    }
    fs::remove_dir_all(&dir).expect("remove the directory");
}
