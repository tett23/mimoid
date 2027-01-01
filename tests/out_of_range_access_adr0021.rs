//! ADR 0021 I1 and ADR 0128 I4: reads and writes outside a buffer give the same result on
//! every backend.

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits, TargetTriple,
    TrapMode, compile_frontend_core,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mimoid_oob_{name}_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create the directory");
        Self(dir)
    }

    fn write(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).expect("write the file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().expect("start the command");
    assert!(
        out.status.success(),
        "{cmd:?}: {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

// -- The module ----------------------------------------------------------------------

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn int(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

fn var(s: &str) -> FrontendExpr {
    FrontendExpr::Var(s.to_owned())
}

fn let_in(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn export(name: &str, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|&p| p.to_owned()).collect(),
        param_types: vec![FrontendValType::Scalar; params.len()],
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

/// `n` bytes of value 7 in `b`.
fn with_bytes(body: FrontendExpr) -> FrontendExpr {
    let fill = prim(PrimOp::BytesFill, vec![var("b"), int(0), var("n"), int(7)]);
    let_in(
        "b",
        prim(PrimOp::BytesNew, vec![var("n")]),
        let_in("_f", fill, body),
    )
}

/// `n` elements of value 7 in `a`.
fn with_array(body: FrontendExpr) -> FrontendExpr {
    let_in("a", prim(PrimOp::ArrayNew, vec![var("n"), int(7)]), body)
}

/// Runs `write`, then reads the bytes at 0 and 7: `b[0] * 1000 + b[7]`.
fn then_read_bytes(write: FrontendExpr) -> FrontendExpr {
    let at = |i| prim(PrimOp::BytesGet, vec![var("b"), int(i)]);
    let first = prim(PrimOp::Mul, vec![at(0), int(1000)]);
    with_bytes(let_in("_w", write, prim(PrimOp::Add, vec![first, at(7)])))
}

fn module() -> FrontendCoreModule {
    let text = || FrontendExpr::StrLit("\u{7}\u{7}\u{7}".to_owned());
    let funcs = vec![
        export(
            "bytes_get",
            &["n", "i"],
            with_bytes(prim(PrimOp::BytesGet, vec![var("b"), var("i")])),
        ),
        export(
            "bytes_set",
            &["n", "i"],
            then_read_bytes(prim(PrimOp::BytesSet, vec![var("b"), var("i"), int(9)])),
        ),
        export(
            "bytes_get_u32",
            &["n", "i"],
            with_bytes(prim(PrimOp::BytesGetU32, vec![var("b"), var("i")])),
        ),
        export(
            "bytes_set_u32",
            &["n", "i"],
            then_read_bytes(prim(
                PrimOp::BytesSetU32,
                vec![var("b"), var("i"), int(0x0909_0909)],
            )),
        ),
        export(
            "bytes_fill",
            &["n", "off", "len"],
            then_read_bytes(prim(
                PrimOp::BytesFill,
                vec![var("b"), var("off"), var("len"), int(9)],
            )),
        ),
        export(
            "bytes_copy",
            &["n", "doff", "soff", "len"],
            let_in(
                "s",
                prim(PrimOp::BytesNew, vec![int(8)]),
                then_read_bytes(prim(
                    PrimOp::BytesCopy,
                    vec![var("b"), var("doff"), var("s"), var("soff"), var("len")],
                )),
            ),
        ),
        export(
            "array_get",
            &["n", "i"],
            with_array(prim(PrimOp::ArrayGet, vec![var("a"), var("i")])),
        ),
        export(
            "array_set",
            &["n", "i"],
            with_array(let_in(
                "_w",
                prim(PrimOp::ArraySet, vec![var("a"), var("i"), int(9)]),
                prim(PrimOp::ArrayGet, vec![var("a"), int(0)]),
            )),
        ),
        export(
            "str_byte_at",
            &["i"],
            prim(PrimOp::StrByteAt, vec![text(), var("i")]),
        ),
        export(
            "str_slice_len",
            &["start", "len"],
            prim(
                PrimOp::StrLen,
                vec![prim(
                    PrimOp::StrSlice,
                    vec![text(), var("start"), var("len")],
                )],
            ),
        ),
    ];
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

// -- The cases -----------------------------------------------------------------------

type Case = (&'static str, Vec<i64>, i64);

/// Indices that no buffer of at most 8 elements holds. The last ones become small when they
/// are truncated to 32 bits, or multiplied by the size of an element in 64 bits.
const FAR: [i64; 9] = [
    i64::MIN,
    -(1 << 32),
    -1,
    8,
    i64::MAX,
    1 << 31,
    1 << 32,
    1 << 61,
    1 << 62,
];

fn byte_cases() -> Vec<Case> {
    let mut cases = vec![
        ("bytes_get", vec![8, 0], 7),
        ("bytes_get", vec![8, 7], 7),
        ("bytes_get", vec![3, 3], -1),
        ("bytes_set", vec![8, 0], 9007),
        ("bytes_set", vec![8, 7], 7009),
        // `b[0]` and `b[7]` of an empty buffer are both -1.
        ("bytes_set", vec![0, 0], -1001),
        ("array_get", vec![8, 7], 7),
        ("array_get", vec![0, 0], 0),
        ("array_set", vec![8, 0], 9),
        ("array_set", vec![0, 0], 0),
        ("str_byte_at", vec![2], 7),
        ("str_byte_at", vec![3], -1),
        ("str_slice_len", vec![1, 1], 1),
        ("str_slice_len", vec![-5, 2], 2),
        ("str_slice_len", vec![1, i64::MAX], 2),
        ("str_slice_len", vec![0, -1], 0),
    ];
    for i in FAR {
        cases.push(("bytes_get", vec![8, i], -1));
        cases.push(("bytes_get", vec![0, i], -1));
        cases.push(("bytes_set", vec![8, i], 7007));
        cases.push(("array_get", vec![8, i], 0));
        cases.push(("array_set", vec![8, i], 7));
        cases.push(("str_byte_at", vec![i], -1));
        cases.push(("str_slice_len", vec![i, 9], if i < 0 { 3 } else { 0 }));
    }
    cases.push(("bytes_get", vec![0, 0], -1));
    cases
}

fn word_and_bulk_cases() -> Vec<Case> {
    let mut cases = vec![
        ("bytes_get_u32", vec![8, 1], 0x0707_0707),
        ("bytes_get_u32", vec![8, 2], 0),
        ("bytes_get_u32", vec![7, 1], 0),
        ("bytes_get_u32", vec![3, 0], 0),
        ("bytes_get_u32", vec![0, 0], 0),
        ("bytes_set_u32", vec![8, 0], 9007),
        ("bytes_set_u32", vec![8, 2], 7007),
        ("bytes_fill", vec![8, 0, 8], 9009),
        ("bytes_fill", vec![8, 1, 8], 7007),
        ("bytes_fill", vec![8, 0, i64::MAX], 7007),
        ("bytes_fill", vec![8, 1, i64::MAX], 7007),
        ("bytes_fill", vec![8, 0, 1 << 32 | 1], 7007),
        ("bytes_copy", vec![8, 0, 0, 8], 0),
        ("bytes_copy", vec![8, 1, 0, 8], 7007),
        ("bytes_copy", vec![8, 0, 1, 8], 7007),
        ("bytes_copy", vec![8, 0, 0, i64::MAX], 7007),
        ("bytes_copy", vec![8, 1, 1, i64::MAX], 7007),
        ("bytes_copy", vec![8, 0, 0, 1 << 32 | 1], 7007),
    ];
    for i in FAR {
        cases.push(("bytes_get_u32", vec![8, i], 0));
        cases.push(("bytes_set_u32", vec![8, i], 7007));
        cases.push(("bytes_fill", vec![8, i, 1], 7007));
        cases.push(("bytes_copy", vec![8, i, 0, 1], 7007));
        cases.push(("bytes_copy", vec![8, 0, i, 1], 7007));
    }
    cases
}

// -- The backends --------------------------------------------------------------------

fn compile(target: TargetTriple, trap_mode: TrapMode) -> Vec<u8> {
    let options = CompileOptions {
        target,
        emit: EmitKind::Obj,
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode,
            ..Default::default()
        },
        ..CompileOptions::for_embedding()
    };
    compile_frontend_core(&module(), &options)
        .expect("compile")
        .artifact
}

fn wasm_results(dir: &TempDir, cases: &[Case]) -> Vec<i64> {
    let wasm = dir.write(
        "m.wasm",
        compile(TargetTriple::Wasm32UnknownUnknown, TrapMode::WasmTrap),
    );
    let calls: String = cases
        .iter()
        .map(|(f, args, _)| {
            let args: Vec<String> = args.iter().map(|a| format!("{a}n")).collect();
            format!("console.log(String(ex.{f}({})));\n", args.join(", "))
        })
        .collect();
    let js = dir.write(
        "run.mjs",
        format!(
            "import fs from 'node:fs';\n\
             const bytes = fs.readFileSync({:?});\n\
             const ex = (await WebAssembly.instantiate(bytes, {{}})).instance.exports;\n{calls}",
            wasm.display().to_string()
        ),
    );
    parse(&run(Command::new("node").arg(js)))
}

const NATIVE: Option<TargetTriple> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(TargetTriple::Aarch64AppleDarwin)
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some(TargetTriple::Aarch64UnknownLinuxGnu)
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some(TargetTriple::X86_64UnknownLinuxGnu)
} else {
    None
};

fn c_driver(cases: &[Case]) -> String {
    let arity: std::collections::BTreeMap<&str, usize> =
        cases.iter().map(|(f, args, _)| (*f, args.len())).collect();
    let externs: String = arity
        .iter()
        .map(|(f, n)| format!("extern int64_t {f}({});\n", vec!["int64_t"; *n].join(", ")))
        .collect();
    let calls: String = cases
        .iter()
        .map(|(f, args, _)| {
            // `INT64_MIN` has no literal in C.
            let args: Vec<String> = args
                .iter()
                .map(|a| format!("(int64_t){}ull", *a as u64))
                .collect();
            format!(
                "  printf(\"%lld\\n\", (long long){f}({}));\n",
                args.join(", ")
            )
        })
        .collect();
    format!(
        "#include <stdint.h>\n#include <stdio.h>\n{externs}int main(void) {{\n{calls}  return 0;\n}}\n"
    )
}

fn native_results(dir: &TempDir, target: TargetTriple, cases: &[Case]) -> Vec<i64> {
    let obj = dir.write("m.o", compile(target, TrapMode::StructuredError));
    let driver = dir.write("driver.c", c_driver(cases));
    let exe = dir.0.join("driver");
    run(Command::new("cc").arg(driver).arg(obj).arg("-o").arg(&exe));
    parse(&run(&mut Command::new(exe)))
}

fn parse(out: &str) -> Vec<i64> {
    out.lines()
        .map(|l| l.parse().expect("an integer"))
        .collect()
}

fn check(name: &str, cases: &[Case]) {
    let dir = TempDir::new(name);
    let differences = |backend: &str, results: Vec<i64>| -> Vec<String> {
        assert_eq!(results.len(), cases.len(), "{backend}");
        cases
            .iter()
            .zip(results)
            .filter(|((_, _, expected), got)| expected != got)
            .map(|((f, args, expected), got)| {
                format!("{backend}: {f}{args:?} = {got}, expected {expected}")
            })
            .collect()
    };
    let mut wrong = differences("wasm", wasm_results(&dir, cases));
    if let Some(target) = NATIVE {
        wrong.extend(differences(
            target.as_str(),
            native_results(&dir, target, cases),
        ));
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn adr0021_i1_out_of_range_access_is_the_same_on_every_backend() {
    check("adr0021", &byte_cases());
}

#[test]
fn adr0128_i4_out_of_range_words_and_ranges_are_the_same_on_every_backend() {
    check("adr0128", &word_and_bulk_cases());
}
