//! Checks that vectorized loops compute exactly what the scalar loops compute (ADR 0098 I1).
//!
//! The fixed loops compare against constants. The generated loops compare `enable_simd = true`,
//! `enable_simd = false`, and `optimize = false` for generated loops. Both run natively on aarch64
//! macOS and x86_64 Linux, and on wasm32; elsewhere `MIMOID_SIMD_X86_RUNNER` may name a program
//! that runs the x86_64 ELF object. The Windows test runs on x86_64 Windows, or anywhere with a
//! `MIMOID_SIMD_WIN64_RUNNER` that runs the COFF object and checks xmm6-xmm15.

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, MCORE_IR_SCHEMA_VERSION,
    PrimOp,
};
use mimoid::{
    CompileOptions, CompileOutput, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits,
    TargetTriple, TrapMode, compile_frontend_core,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

type E = FrontendExpr;
type T = FrontendValType;
type P = PrimOp;

const TWO62: i64 = 1 << 62;

fn v(s: &str) -> E {
    E::Var(s.to_owned())
}

fn int(n: i64) -> E {
    E::IntLit(n)
}

fn prim(op: P, args: Vec<E>) -> E {
    E::Prim { op, args }
}

fn bin(op: P, a: E, b: E) -> E {
    prim(op, vec![a, b])
}

fn add(a: E, b: E) -> E {
    bin(P::Add, a, b)
}

fn let_(name: &str, value: E, body: E) -> E {
    E::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn if_(c: E, t: E, e: E) -> E {
    E::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}

fn app(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn jump(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: true,
    }
}

fn func(name: &str, is_pub: bool, params: &[(&str, T)], ret_type: T, body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| p.0.to_owned()).collect(),
        param_types: params.iter().map(|p| p.1).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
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

/// Element initializers and order-sensitive checksums, which are never vectorized.
fn support() -> Vec<FrontendFunc> {
    let mut out = Vec::new();
    for (suffix, get, set, ty) in [
        ("a", P::ArrayGet, P::ArraySet, T::HeapPtr),
        ("b", P::BytesGet, P::BytesSet, T::Bytes),
    ] {
        let init = format!("init_{suffix}");
        let elem = add(v("base"), bin(P::Mul, v("i"), v("step")));
        out.push(func(
            &init,
            false,
            &[
                ("t", ty),
                ("i", T::Scalar),
                ("n", T::Scalar),
                ("base", T::Scalar),
                ("step", T::Scalar),
                ("at", T::Scalar),
                ("odd", T::Scalar),
            ],
            T::Scalar,
            if_(
                bin(P::Lt, v("i"), v("n")),
                let_(
                    "_u",
                    prim(
                        set,
                        vec![
                            v("t"),
                            v("i"),
                            if_(bin(P::Eq, v("i"), v("at")), v("odd"), elem),
                        ],
                    ),
                    jump(
                        &init,
                        vec![
                            v("t"),
                            add(v("i"), int(1)),
                            v("n"),
                            v("base"),
                            v("step"),
                            v("at"),
                            v("odd"),
                        ],
                    ),
                ),
                int(0),
            ),
        ));
        let hash = format!("hash_{suffix}");
        out.push(func(
            &hash,
            false,
            &[
                ("t", ty),
                ("i", T::Scalar),
                ("n", T::Scalar),
                ("h", T::Scalar),
            ],
            T::Scalar,
            if_(
                bin(P::Lt, v("i"), v("n")),
                jump(
                    &hash,
                    vec![
                        v("t"),
                        add(v("i"), int(1)),
                        v("n"),
                        add(
                            bin(P::Mul, v("h"), int(1_000_003)),
                            bin(get, v("t"), v("i")),
                        ),
                    ],
                ),
                v("h"),
            ),
        ));
    }
    out
}

/// `t = new array/bytes of n`, filled with `base + i * step` except for `odd` at index `at`.
fn with_buffer(bytes: bool, name: &str, n: E, fill: [E; 4], body: E) -> E {
    let (new, init) = if bytes {
        (prim(P::BytesNew, vec![n.clone()]), "init_b")
    } else {
        (prim(P::ArrayNew, vec![n.clone(), int(0)]), "init_a")
    };
    let [base, step, at, odd] = fill;
    let_(
        name,
        new,
        let_(
            &format!("_{name}"),
            app(init, vec![v(name), int(0), n, base, step, at, odd]),
            body,
        ),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Simd,
    /// With fuel accounting, which uses other branches in the vector loops.
    Metered {
        simd: bool,
        exact: bool,
    },
    /// `Simd` on a processor without AVX2. Only x86_64 checks for it.
    NoAvx2,
    Scalar,
    NoOpt,
}

impl Mode {
    fn metered(self) -> bool {
        matches!(self, Self::Metered { .. })
    }
}

/// The Wasm targets that make a library. `wasm32-wasip2` only makes programs.
const WASM_LIBRARY_TARGETS: [TargetTriple; 2] = [
    TargetTriple::Wasm32UnknownUnknown,
    TargetTriple::Wasm32Wasip1,
];

fn options(target: TargetTriple, mode: Mode) -> CompileOptions {
    let wasm = WASM_LIBRARY_TARGETS.contains(&target);
    CompileOptions {
        target,
        // Only a library exports the runtime functions that read the fuel and the heap.
        emit: if wasm || mode.metered() {
            EmitKind::StaticLib
        } else {
            EmitKind::Obj
        },
        symbol_prefix: (!wasm).then(|| "mimoid_".to_owned()),
        host_dispatch: if target == TargetTriple::Aarch64AppleDarwin {
            HostDispatchMode::DirectExtern
        } else {
            HostDispatchMode::default()
        },
        optimize: mode != Mode::NoOpt,
        // The loaders of other platforms do not serve the system calls that reserve a stack.
        run_stack_bytes: if native_target() == Some(target) {
            CompileOptions::default().run_stack_bytes
        } else {
            0
        },
        enable_simd: matches!(
            mode,
            Mode::Simd | Mode::NoAvx2 | Mode::Metered { simd: true, .. }
        ),
        limits: ResourceLimits {
            metering: match mode {
                Mode::Metered { exact: true, .. } => MeteringMode::Exact,
                Mode::Metered { exact: false, .. } => MeteringMode::Aggregated,
                _ => MeteringMode::Disabled,
            },
            default_step_limit: i64::MAX / 2,
            trap_mode: if wasm {
                TrapMode::WasmTrap
            } else {
                TrapMode::StructuredError
            },
            ..Default::default()
        },
        ..CompileOptions::default()
    }
}

fn compile(m: &FrontendCoreModule, target: TargetTriple, mode: Mode) -> CompileOutput {
    compile_frontend_core(m, &options(target, mode))
        .unwrap_or_else(|e| panic!("{target:?} {mode:?}: {e:?}"))
}

/// An exported function and its arguments.
type Call = (String, Vec<i64>);

/// The object file inside a static library, or the object file itself.
fn object(artifact: &[u8]) -> &[u8] {
    let Some(mut rest) = artifact.strip_prefix(b"!<arch>\n") else {
        return artifact;
    };
    let mut largest: &[u8] = &[];
    while rest.len() >= 60 {
        let size: usize = std::str::from_utf8(&rest[48..58])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .expect("archive member size");
        let member = &rest[60..60 + size];
        if member.len() > largest.len() {
            largest = member;
        }
        rest = &rest[(60 + size + size % 2).min(rest.len())..];
    }
    // Mach-O archives put the padded member name before its contents.
    let magic = [0xCF, 0xFA, 0xED, 0xFE];
    let start = largest.windows(4).take(256).position(|w| w == magic);
    &largest[start.unwrap_or(0)..]
}

/// The result that `run_wasm` reports for a call that traps.
const TRAPPED: i64 = i64::MIN + 0x7472_6170;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimoid_simd_{}_{name}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn has_tool(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run_checked(cmd: &mut Command, stdin: &str) -> String {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut input = child.stdin.take().expect("stdin");
    let text = stdin.to_owned();
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(text.as_bytes());
    });
    let out = child.wait_with_output().expect("wait");
    writer.join().expect("writer");
    assert!(
        out.status.success(),
        "{cmd:?} failed ({:?}) after {} results: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout).lines().count(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn parse_results(out: &str, calls: &[Call]) -> Vec<i64> {
    let vals: Vec<i64> = out.lines().map(|l| l.parse().expect("integer")).collect();
    assert_eq!(vals.len(), calls.len());
    vals
}

/// The target whose objects link and run on this machine.
fn native_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64PcWindowsMsvc)
    } else {
        None
    }
}

fn run_native(dir: &std::path::Path, obj: &[u8], calls: &[Call]) -> Vec<i64> {
    let names: BTreeSet<&str> = calls.iter().map(|c| c.0.as_str()).collect();
    let mut c = "#include <stdint.h>\n#include <stdio.h>\n#ifndef _WIN32\n#include <unistd.h>\n#endif\ntypedef int64_t (*F)(int64_t,int64_t,int64_t,int64_t,int64_t,int64_t);\n".to_owned();
    for n in &names {
        let _ = writeln!(c, "extern int64_t mimoid_{n}();");
    }
    c.push_str("static const struct { F f; int64_t a[6]; } calls[] = {\n");
    for (n, args) in calls {
        let _ = write!(c, "{{(F)mimoid_{n},{{");
        for a in args {
            let _ = write!(c, "(int64_t){}ull,", a.cast_unsigned());
        }
        c.push_str("0}},\n");
    }
    c.push_str("};\nint main(void) {\n#ifndef _WIN32\n  alarm(60);\n#endif\n  for (unsigned i = 0; i < sizeof calls / sizeof *calls; i++) {\n    const int64_t *a = calls[i].a;\n    printf(\"%lld\\n\", (long long)calls[i].f(a[0],a[1],a[2],a[3],a[4],a[5]));\n    fflush(stdout);\n  }\n}\n");
    fs::write(dir.join("m.o"), obj).expect("write");
    fs::write(dir.join("d.c"), c).expect("write");
    let exe = link(dir, "-O0");
    parse_results(&run_checked(&mut Command::new(exe), ""), calls)
}

/// Links `d.c` and `m.o` into a program.
fn link(dir: &std::path::Path, level: &str) -> PathBuf {
    // `cl.exe` does not accept the GNU assembly of the Windows test.
    let compilers: &[&str] = if cfg!(windows) {
        &["clang", "gcc"]
    } else {
        &["cc"]
    };
    let cc = compilers
        .iter()
        .find(|name| has_tool(name))
        .expect("C compiler");
    let exe = dir.join("d.exe");
    run_checked(
        Command::new(cc)
            .args(["-w", level, "-o"])
            .arg(&exe)
            .arg(dir.join("d.c"))
            .arg(dir.join("m.o")),
        "",
    );
    exe
}

/// Runs the calls with Node.js. A trap counts as the value `TRAPPED`.
fn run_wasm(dir: &std::path::Path, wasm: &[u8], calls: &[Call]) -> Vec<i64> {
    const SCRIPT: &str = "import fs from 'node:fs';
const [wasm, list] = process.argv.slice(2).map((p) => fs.readFileSync(p));
const { instance } = await WebAssembly.instantiate(wasm, {});
const out = [];
for (const [name, ...args] of JSON.parse(list)) {
  const values = args.map((a) => BigInt(a));
  // The depth limit is an i32.
  if (name === '__mimoid_set_limits') values[1] = Number(values[1]);
  try {
    out.push(instance.exports[name](...values) ?? 0n);
  } catch (e) {
    if (!(e instanceof WebAssembly.RuntimeError)) throw e;
    out.push(TRAPPED);
  }
}
console.log(out.join('\\n'));
";
    fs::write(dir.join("m.wasm"), wasm).expect("write");
    let script = SCRIPT.replace("TRAPPED", &format!("{TRAPPED}n"));
    fs::write(dir.join("run.mjs"), script).expect("write");
    let list: Vec<String> = calls
        .iter()
        .map(|(n, args)| {
            let args: String = args.iter().map(|a| format!(",\"{a}\"")).collect();
            format!("[\"{n}\"{args}]")
        })
        .collect();
    fs::write(dir.join("calls.json"), format!("[{}]", list.join(","))).expect("write");
    let mut node = Command::new("node");
    node.args(["run.mjs", "m.wasm", "calls.json"])
        .current_dir(dir);
    parse_results(&run_checked(&mut node, ""), calls)
}

fn run_x86(dir: &std::path::Path, runner: &str, obj: &[u8], calls: &[Call]) -> Vec<i64> {
    let path = dir.join("m.x86.o");
    fs::write(&path, obj).expect("write");
    let input = calls.iter().fold(String::new(), |mut s, (n, args)| {
        let _ = write!(s, "mimoid_{n}");
        for a in args {
            let _ = write!(s, " {}", a.cast_unsigned());
        }
        s.push('\n');
        s
    });
    parse_results(&run_checked(Command::new(runner).arg(&path), &input), calls)
}

fn assert_same(what: &str, calls: &[Call], got: &[i64], want: &[i64]) {
    let bad: Vec<String> = calls
        .iter()
        .zip(got.iter().zip(want))
        .filter(|(_, (g, w))| g != w)
        .map(|((n, a), (g, w))| format!("{n}{a:?} = {g}, want {w}"))
        .collect();
    assert!(
        bad.is_empty(),
        "{what}: {} of {} calls differ:\n{}",
        bad.len(),
        calls.len(),
        bad[..bad.len().min(40)].join("\n")
    );
}

/// A way to run compiled code on this machine.
#[derive(Debug, Clone)]
enum Runner {
    Native(TargetTriple),
    /// A program that loads the object of the target.
    Loader(TargetTriple, String),
    Node,
}

impl Runner {
    fn available() -> Vec<Self> {
        let mut runners: Vec<Self> = native_target().map(Self::Native).into_iter().collect();
        for (variable, target) in [
            (
                "MIMOID_SIMD_X86_RUNNER",
                TargetTriple::X86_64UnknownLinuxGnu,
            ),
            (
                "MIMOID_SIMD_WIN64_RUNNER",
                TargetTriple::X86_64PcWindowsMsvc,
            ),
        ] {
            if let Ok(program) = std::env::var(variable) {
                runners.push(Self::Loader(target, program));
            }
        }
        if has_tool("node") {
            runners.push(Self::Node);
        } else {
            assert!(
                std::env::var_os("MIMOID_SIMD_REQUIRE_WASM").is_none(),
                "node is needed to run the Wasm builds"
            );
        }
        runners
    }

    fn target(&self) -> TargetTriple {
        match self {
            Self::Native(target) | Self::Loader(target, _) => *target,
            Self::Node => TargetTriple::Wasm32UnknownUnknown,
        }
    }

    fn run_artifact(&self, dir: &std::path::Path, out: &[u8], calls: &[Call]) -> Vec<i64> {
        match self {
            Self::Native(_) => run_native(dir, out, calls),
            Self::Loader(_, program) => run_x86(dir, program, out, calls),
            Self::Node => run_wasm(dir, out, calls),
        }
    }

    fn run(
        &self,
        dir: &std::path::Path,
        m: &FrontendCoreModule,
        mode: Mode,
        calls: &[Call],
    ) -> Vec<i64> {
        let out = compile(m, self.target(), mode);
        let code = if matches!(self, Self::Node) {
            &out.wasm
        } else {
            object(&out.artifact)
        };
        if mode != Mode::NoAvx2 {
            return self.run_artifact(dir, code, calls);
        }
        let mut code = code.to_vec();
        let checks = deny_avx2(&mut code);
        assert_eq!(checks, out.stats.vectorized_loops, "AVX2 checks");
        self.run_artifact(dir, &code, calls)
    }
}

/// Turns every `cmp rax, 2; jne` that reads the kept answer of the AVX2 check into one that never
/// finds it, and returns how many there are.
fn deny_avx2(code: &mut [u8]) -> usize {
    let test = [0x48, 0x81, 0xF8, 2, 0, 0, 0, 0x0F, 0x85];
    let mut checks = 0;
    for at in 0..code.len().saturating_sub(test.len()) {
        if code[at..].starts_with(&test) {
            code[at + 3] = 3;
            checks += 1;
        }
    }
    checks
}

/// What one call did under fuel accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    value: i64,
    fuel: i64,
    /// Bytes still allocated after the call.
    heap: i64,
}

const FUEL: i64 = 1 << 40;

fn measure(
    runner: &Runner,
    dir: &std::path::Path,
    m: &FrontendCoreModule,
    mode: Mode,
    calls: &[Call],
) -> Vec<Usage> {
    let runtime = |name: &str, args: &[i64]| (format!("__mimoid_{name}"), args.to_vec());
    let list: Vec<Call> = calls
        .iter()
        .flat_map(|call| {
            [
                runtime("reset_heap", &[]),
                runtime("set_limits", &[FUEL, 0, 0]),
                call.clone(),
                runtime("remaining_fuel", &[]),
                runtime("heap_in_use", &[]),
            ]
        })
        .collect();
    runner
        .run(dir, m, mode, &list)
        .chunks(5)
        .map(|c| Usage {
            value: c[2],
            fuel: FUEL - c[3],
            heap: c[4],
        })
        .collect()
}

/// Calls each function with half the fuel in `needed`, and returns whether it ran out.
fn exhaust(
    runner: &Runner,
    dir: &std::path::Path,
    m: &FrontendCoreModule,
    mode: Mode,
    calls: &[Call],
    needed: &[i64],
) -> Vec<bool> {
    let runtime = |name: &str, args: &[i64]| (format!("__mimoid_{name}"), args.to_vec());
    let list: Vec<Call> = calls
        .iter()
        .zip(needed)
        .flat_map(|(call, fuel)| {
            [
                runtime("reset_heap", &[]),
                runtime("set_limits", &[fuel / 2, 0, 0]),
                call.clone(),
                runtime("last_error", &[]),
            ]
        })
        .collect();
    runner
        .run(dir, m, mode, &list)
        .chunks(4)
        .map(|c| c[2] == TRAPPED || c[3] == 1)
        .collect()
}

/// Compares the vectorized build with the scalar one under fuel accounting: the same values and
/// heap use, at least the same fuel, and no way around the limit.
///
/// wasm32 also charges for each allocation, and a vector loop allocates no boxes for large
/// integers. `floor` holds the fuel that the scalar build needs on a native target, which charges
/// for iterations only.
fn check_limits(
    runner: &Runner,
    dir: &std::path::Path,
    what: &str,
    m: &FrontendCoreModule,
    exact: bool,
    (calls, want): (&[Call], &[i64]),
    floor: Option<&[i64]>,
) -> Vec<i64> {
    let mode = Mode::Metered { simd: true, exact };
    let scalar = measure(runner, dir, m, Mode::Metered { simd: false, exact }, calls);
    let simd = measure(runner, dir, m, mode, calls);
    let values = |all: &[Usage]| all.iter().map(|u| u.value).collect::<Vec<_>>();
    assert_same(
        &format!("{what} metered scalar"),
        calls,
        &values(&scalar),
        want,
    );
    assert_same(&format!("{what} {mode:?}"), calls, &values(&simd), want);
    let mut needed: Vec<i64> = scalar.iter().map(|u| u.fuel).collect();
    if let Some(floor) = floor {
        for (n, f) in needed.iter_mut().zip(floor) {
            *n = (*n).min(*f);
        }
    }
    let ran_out = exhaust(runner, dir, m, mode, calls, &needed);
    let bad: Vec<String> = calls
        .iter()
        .zip(needed.iter().zip(scalar.iter().zip(&simd)).zip(ran_out))
        .filter(|(_, ((n, (a, b)), out))| b.fuel < **n || b.heap != a.heap || !out)
        .map(|((n, args), (u, out))| format!("{n}{args:?}: {u:?}, ran out {out}"))
        .collect();
    assert!(
        bad.is_empty(),
        "{what} {mode:?}: limits of {} calls differ (needed, scalar, vectorized):\n{}",
        bad.len(),
        bad[..bad.len().min(20)].join("\n")
    );
    needed
}

/// Runs `calls` on every available target in every mode and compares against `expected`, or
/// against the first unoptimized build when there is none. Returns the vectorized loop counts
/// for 128-bit and 256-bit lanes.
fn check(
    name: &str,
    m: &FrontendCoreModule,
    calls: &[Call],
    expected: Option<Vec<i64>>,
) -> (usize, usize) {
    let dir = temp_dir(name);
    let mut want = expected;
    let mut iterations: Option<Vec<i64>> = None;
    for runner in Runner::available() {
        let x86 = !matches!(
            runner.target(),
            TargetTriple::Aarch64AppleDarwin | TargetTriple::Wasm32UnknownUnknown
        );
        let modes = [Mode::NoOpt, Mode::Scalar, Mode::Simd, Mode::NoAvx2];
        for &mode in &modes[..if x86 { 4 } else { 3 }] {
            let got = runner.run(&dir, m, mode, calls);
            let want = want.get_or_insert_with(|| got.clone());
            assert_same(&format!("{name} {runner:?} {mode:?}"), calls, &got, want);
        }
        let want = want.as_deref().expect("reference");
        let what = format!("{name} {runner:?}");
        let list = (calls, want);
        if matches!(runner, Runner::Node) {
            check_limits(&runner, &dir, &what, m, true, list, None);
            if let Some(floor) = &iterations {
                check_limits(&runner, &dir, &what, m, false, list, Some(floor));
            }
        } else {
            check_limits(&runner, &dir, &what, m, true, list, None);
            iterations = Some(check_limits(&runner, &dir, &what, m, false, list, None));
        }
    }
    let wasm = compile(m, TargetTriple::Wasm32UnknownUnknown, Mode::Simd);
    // Equal modules return equal values, so running one of them is enough.
    let wasip1 = compile(m, TargetTriple::Wasm32Wasip1, Mode::Simd);
    assert!(wasm.wasm == wasip1.wasm, "{name}: wasm32-wasip1 differs");
    let x86 = compile(m, TargetTriple::X86_64UnknownLinuxGnu, Mode::Simd);
    let _ = fs::remove_dir_all(&dir);
    (wasm.stats.vectorized_loops, x86.stats.vectorized_loops)
}

/// `go n acc` counting down to 0, in the shape and types of the caller's choice.
fn down(name: &str, is_pub: bool, t: T, red: E) -> FrontendFunc {
    func(
        name,
        is_pub,
        &[("n", t), ("acc", t)],
        t,
        if_(
            bin(P::Eq, v("n"), int(0)),
            v("acc"),
            jump(name, vec![bin(P::Sub, v("n"), int(1)), red]),
        ),
    )
}

/// A loop over `d[i]`, `a[i]` with an optional store and reduction, up to `n`.
fn mem_loop(name: &str, bytes: bool, store: Option<E>, red: E) -> FrontendFunc {
    let (get, set, ty) = if bytes {
        (P::BytesGet, P::BytesSet, T::Bytes)
    } else {
        (P::ArrayGet, P::ArraySet, T::HeapPtr)
    };
    let next = jump(
        name,
        vec![v("d"), v("a"), add(v("i"), int(1)), v("n"), v("k"), red],
    );
    let body = match store {
        Some(s) => let_("_s", prim(set, vec![v("d"), v("i"), s]), next),
        None => next,
    };
    func(
        name,
        false,
        &[
            ("d", ty),
            ("a", ty),
            ("i", T::Scalar),
            ("n", T::Scalar),
            ("k", T::Scalar),
            ("acc", T::Scalar),
        ],
        T::Scalar,
        if_(
            bin(P::Lt, v("i"), v("n")),
            let_("x", bin(get, v("a"), v("i")), body),
            v("acc"),
        ),
    )
}

fn entry(name: &str, params: &[&str], body: E) -> FrontendFunc {
    let params: Vec<(&str, T)> = params.iter().map(|p| (*p, T::Scalar)).collect();
    func(name, true, &params, T::Scalar, body)
}

#[test]
fn adr0171_i1_i4_fixed_loops_match_constants() {
    let n = || v("n");
    let acc = || v("acc");
    let x = || v("x");
    let mut fs = support();
    let mut calls: Vec<Call> = Vec::new();
    let mut want: Vec<i64> = Vec::new();
    let mut case = |name: &str, args: &[i64], w: i64| {
        calls.push((name.to_owned(), args.to_vec()));
        want.push(w);
    };

    // Uniform (tagged) induction variables and invariants must be decoded.
    fs.push(down("sum_u", true, T::Unknown, add(acc(), n())));
    fs.push(entry(
        "e_sum_u",
        &["n", "acc"],
        app("sum_u", vec![n(), acc()]),
    ));
    for (i, w) in [
        (0, 0),
        (1, 1),
        (2, 3),
        (3, 6),
        (4, 10),
        (5, 15),
        (9, 45),
        (10, 55),
    ] {
        case("e_sum_u", &[i, 0], w);
    }
    case("e_sum_u", &[10, 5], 60);
    case("e_sum_u", &[10, TWO62 - 4], 4_611_686_018_427_387_955);
    fs.push(func(
        "add_k",
        true,
        &[("n", T::Unknown), ("k", T::Unknown), ("acc", T::Unknown)],
        T::Unknown,
        if_(
            bin(P::Eq, n(), int(0)),
            acc(),
            jump(
                "add_k",
                vec![bin(P::Sub, n(), int(1)), v("k"), add(acc(), v("k"))],
            ),
        ),
    ));
    fs.push(entry(
        "e_add_k",
        &["n", "k"],
        app("add_k", vec![n(), v("k"), int(0)]),
    ));
    case("e_add_k", &[10, 7], 70);
    case("e_add_k", &[3, TWO62], 3i64.wrapping_mul(TWO62));

    // Exact integers, whose type is only known after inference, are never vectorized.
    let big = |w: u64| E::BigIntLit {
        neg: false,
        words: vec![w],
    };
    fs.push(func(
        "add_exact",
        false,
        &[("n", T::Unknown), ("k", T::Unknown), ("acc", T::Unknown)],
        T::Unknown,
        if_(
            bin(P::Eq, n(), int(0)),
            acc(),
            jump(
                "add_exact",
                vec![bin(P::Sub, n(), int(1)), v("k"), add(acc(), v("k"))],
            ),
        ),
    ));
    fs.push(entry(
        "e_add_exact",
        &["n"],
        bin(P::Eq, app("add_exact", vec![n(), big(7), big(0)]), big(28)),
    ));
    case("e_add_exact", &[4], 1);

    // The stepped induction variable, register pressure, and wrapping accumulators.
    let nm1 = || bin(P::Sub, n(), int(1));
    let typed: [(&str, E, i64); 6] = [
        ("t_sum", add(acc(), n()), 55),
        ("t_next", add(acc(), nm1()), 45),
        ("t_sq", add(acc(), bin(P::Mul, n(), n())), 385),
        (
            "t_lin",
            add(acc(), add(bin(P::Mul, n(), int(3)), int(7))),
            235,
        ),
        ("t_xor", add(acc(), bin(P::BitXor, n(), int(3))), 55),
        (
            "t_deep",
            add(
                acc(),
                bin(
                    P::BitXor,
                    add(bin(P::Mul, n(), int(5)), bin(P::BitAnd, n(), int(6))),
                    add(bin(P::BitOr, n(), int(9)), bin(P::Mul, nm1(), int(11))),
                ),
            ),
            (1..=10i64)
                .map(|n| (n * 5 + (n & 6)) ^ ((n | 9) + (n - 1) * 11))
                .sum(),
        ),
    ];
    for (name, red, w) in typed {
        fs.push(down(name, true, T::Scalar, red));
        case(name, &[10, 0], w);
    }
    case("t_sum", &[10, i64::MAX], -9_223_372_036_854_775_754);

    // One accumulator feeding another.
    fs.push(func(
        "two",
        true,
        &[("n", T::Scalar), ("a", T::Scalar), ("b", T::Scalar)],
        T::Scalar,
        if_(
            bin(P::Eq, n(), int(0)),
            v("a"),
            jump("two", vec![nm1(), add(v("a"), v("b")), add(v("b"), n())]),
        ),
    ));
    case("two", &[10, 0, 0], 330);
    // Two independent accumulators.
    fs.push(func(
        "pair",
        true,
        &[("n", T::Scalar), ("a", T::Scalar), ("b", T::Scalar)],
        T::Scalar,
        if_(
            bin(P::Eq, n(), int(0)),
            add(bin(P::Mul, v("a"), int(1000)), v("b")),
            jump(
                "pair",
                vec![
                    nm1(),
                    add(v("a"), n()),
                    bin(P::BitXor, v("b"), bin(P::Mul, n(), int(3))),
                ],
            ),
        ),
    ));
    case(
        "pair",
        &[10, 1, 2],
        56_000 + (1..=10i64).fold(2, |b, n| b ^ (n * 3)),
    );

    // Counting up to the largest integer, and with extreme limits.
    fs.push(func(
        "up",
        true,
        &[("i", T::Scalar), ("n", T::Scalar), ("acc", T::Scalar)],
        T::Scalar,
        if_(
            bin(P::Lt, v("i"), n()),
            jump("up", vec![add(v("i"), int(1)), n(), add(acc(), int(1))]),
            acc(),
        ),
    ));
    case("up", &[i64::MAX - 2, i64::MAX, 0], 2);
    case("up", &[i64::MAX - 9, i64::MAX, 0], 9);
    case("up", &[5, i64::MIN, 0], 0);
    case("up", &[-9, 4, 0], 13);

    // Every length that the scalar loop runs alone, and those where the vector loop takes over.
    for k in (0..=17).chain(23..=26) {
        case("t_sum", &[k, 5], 5 + (1..=k).sum::<i64>());
        case("t_next", &[k, 5], 5 + (0..k).sum::<i64>());
        case("t_sq", &[k, 5], 5 + (1..=k).map(|n| n * n).sum::<i64>());
        let (a, _) = (1..=k).rev().fold((1, 2), |(a, b), n| (a + b, b + n));
        case("two", &[k, 1, 2], a);
        let (a, b) = (1..=k).fold((1, 2), |(a, b), n| (a + n, b ^ (n * 3)));
        case("pair", &[k, 1, 2], a * 1000 + b);
        case("up", &[-3, k - 3, 4], k + 4);
    }

    // A value computed before the exit test.
    fs.push(func(
        "header",
        true,
        &[("n", T::Scalar), ("acc", T::Scalar)],
        T::Scalar,
        let_(
            "m",
            bin(P::BitXor, n(), int(64)),
            if_(
                bin(P::Eq, n(), int(0)),
                add(acc(), v("m")),
                jump("header", vec![nm1(), add(acc(), v("m"))]),
            ),
        ),
    ));
    case("header", &[10, 0], 759);

    // Arrays: stored indices, boxed elements read, produced, and overwritten.
    let fill = |base: i64, step: i64, at: i64, odd: i64| [int(base), int(step), int(at), int(odd)];
    fs.push(mem_loop("fill_i", false, Some(v("i")), acc()));
    fs.push(mem_loop("sum_a", false, None, add(acc(), x())));
    fs.push(mem_loop("map_a", false, Some(add(x(), v("k"))), acc()));
    fs.push(mem_loop("copy_a", false, Some(x()), acc()));
    fs.push(entry(
        "e_fill_sum",
        &["n"],
        with_buffer(
            false,
            "d",
            n(),
            fill(0, 0, -1, 0),
            with_buffer(
                false,
                "a",
                n(),
                fill(0, 0, -1, 0),
                let_(
                    "_l",
                    app("fill_i", vec![v("d"), v("a"), int(0), n(), int(0), int(0)]),
                    app("sum_a", vec![v("a"), v("d"), int(0), n(), int(0), int(0)]),
                ),
            ),
        ),
    ));
    case("e_fill_sum", &[6], 15);
    case("e_fill_sum", &[33], 528);
    fs.push(entry(
        "e_sum_a",
        &["n", "base", "at", "odd"],
        with_buffer(
            false,
            "a",
            n(),
            [v("base"), int(0), v("at"), v("odd")],
            app("sum_a", vec![v("a"), v("a"), int(0), n(), int(0), int(0)]),
        ),
    ));
    case("e_sum_a", &[3, TWO62, -1, 0], 3i64.wrapping_mul(TWO62));
    case("e_sum_a", &[9, 2, 7, TWO62], TWO62 + 16);
    case("e_sum_a", &[9, 2, 0, i64::MIN], i64::MIN + 16);
    fs.push(entry(
        "e_map_a",
        &["n", "base", "at", "odd", "k"],
        with_buffer(
            false,
            "d",
            n(),
            [int(0), int(0), v("at"), v("odd")],
            with_buffer(
                false,
                "a",
                n(),
                [v("base"), int(0), int(-1), int(0)],
                let_(
                    "_l",
                    app("map_a", vec![v("d"), v("a"), int(0), n(), v("k"), int(0)]),
                    bin(P::ArrayGet, v("d"), int(4)),
                ),
            ),
        ),
    ));
    case("e_map_a", &[8, 1, -1, 0, 2], 3);
    case("e_map_a", &[8, TWO62 - 1, -1, 0, 0], TWO62 - 1);
    case("e_map_a", &[8, TWO62 - 1, -1, 0, 1], TWO62);
    case("e_map_a", &[8, 0, -1, 0, TWO62], TWO62);
    case("e_map_a", &[8, 0, -1, 0, -TWO62], -TWO62);
    case("e_map_a", &[8, 0, -1, 0, -TWO62 - 1], -TWO62 - 1);
    case("e_map_a", &[8, 1, 4, TWO62, 2], 3);
    // Arrays of strings: copying must keep the elements and their reference counts.
    fs.push(entry(
        "e_copy_str",
        &["n"],
        let_(
            "s",
            prim(
                P::Append,
                vec![E::StrLit("he".to_owned()), E::StrLit("llo".to_owned())],
            ),
            let_(
                "a",
                prim(P::ArrayNew, vec![n(), v("s")]),
                let_(
                    "d",
                    prim(P::ArrayNew, vec![n(), int(0)]),
                    let_(
                        "_l",
                        app("copy_a", vec![v("d"), v("a"), int(0), n(), int(0), int(0)]),
                        let_(
                            "_m",
                            app("copy_a", vec![v("a"), v("d"), int(0), n(), int(0), int(0)]),
                            add(
                                bin(
                                    P::Mul,
                                    int(10),
                                    prim(P::StrLen, vec![bin(P::ArrayGet, v("d"), int(3))]),
                                ),
                                prim(P::StrLen, vec![bin(P::ArrayGet, v("a"), int(2))]),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    ));
    case("e_copy_str", &[9], 55);

    // Bytes: sums wider than 8 bits, values above 255, multiplication, and empty input.
    fs.push(mem_loop("sum_b", true, None, add(acc(), x())));
    fs.push(mem_loop("and_b", true, None, bin(P::BitAnd, acc(), x())));
    fs.push(mem_loop("or_b", true, None, bin(P::BitOr, acc(), x())));
    fs.push(mem_loop("xor_b", true, None, bin(P::BitXor, acc(), x())));
    fs.push(mem_loop(
        "or_wide_b",
        true,
        None,
        bin(P::BitOr, acc(), add(x(), int(100))),
    ));
    fs.push(mem_loop(
        "xor_k_b",
        true,
        None,
        bin(P::BitXor, acc(), bin(P::BitXor, x(), v("k"))),
    ));
    fs.push(mem_loop(
        "mul_b",
        true,
        Some(bin(P::Mul, x(), int(3))),
        acc(),
    ));
    fs.push(mem_loop("map_b", true, Some(add(x(), v("k"))), acc()));
    fs.push(mem_loop("fill_b", true, Some(v("i")), acc()));
    for op in ["sum_b", "and_b", "or_b", "xor_b", "or_wide_b", "xor_k_b"] {
        fs.push(entry(
            &format!("e_{op}"),
            &["n", "base", "acc", "k"],
            with_buffer(
                true,
                "a",
                n(),
                [v("base"), int(0), int(-1), int(0)],
                app(op, vec![v("a"), v("a"), int(0), n(), v("k"), acc()]),
            ),
        ));
    }
    for op in ["mul_b", "map_b", "fill_b"] {
        fs.push(entry(
            &format!("e_{op}"),
            &["n", "base", "k", "at"],
            with_buffer(
                true,
                "d",
                n(),
                fill(0, 0, -1, 0),
                with_buffer(
                    true,
                    "a",
                    n(),
                    [v("base"), int(0), int(-1), int(0)],
                    let_(
                        "_l",
                        app(op, vec![v("d"), v("a"), int(0), n(), v("k"), int(0)]),
                        bin(P::BytesGet, v("d"), v("at")),
                    ),
                ),
            ),
        ));
    }
    for len in [0, 1, 15, 16, 17, 31, 32, 33] {
        let some = i64::from(len > 0);
        case("e_sum_b", &[len, 200, 0, 0], 200 * len);
        case(
            "e_and_b",
            &[len, 200, -1, 0],
            if len > 0 { 200 } else { -1 },
        );
        case(
            "e_and_b",
            &[len, 200, 0x1234, 0],
            if len > 0 { 0 } else { 0x1234 },
        );
        case("e_or_b", &[len, 200, -512, 0], -512 + 200 * some);
        case("e_xor_b", &[len, 200, 1000, 0], 1000 ^ (200 * (len & 1)));
        case("e_or_wide_b", &[len, 200, 0, 0], 300 * some);
        case("e_xor_k_b", &[len, 200, 5, 7], 5 ^ ((200 ^ 7) * (len & 1)));
        case(
            "e_xor_k_b",
            &[len, 200, 5, 1 << 40],
            5 ^ ((200 ^ (1 << 40)) * (len & 1)),
        );
        if len == 0 {
            continue;
        }
        for at in [0, len - 1] {
            case("e_mul_b", &[len, 5, 0, at], 15);
            case("e_map_b", &[len, 200, 100, at], 44);
            case("e_fill_b", &[len, 0, 0, at], at);
        }
    }
    case("e_fill_b", &[16, 0, 0, 3], 3);

    let counts = check("fixed", &module(fs), &calls, Some(want));
    eprintln!("fixed cases: {} calls, vectorized {counts:?}", calls.len());
}

/// Exact integers stay scalar also when the loop body itself holds a fast path for immediates.
#[test]
fn adr0171_i1_exact_fast_paths_stay_scalar() {
    let acc = || v("acc");
    let k = || v("k");
    let small = |e: E| prim(P::ExactIsSmall, vec![e]);
    let raw = |e: E| prim(P::ExactSmallVal, vec![e]);
    let tag = |e: E| prim(P::ExactFromSmall, vec![e]);
    let sum = || add(raw(acc()), raw(k()));
    let round_trip = bin(P::AShr, bin(P::Shl, sum(), int(1)), int(1));
    let fits = bin(P::Eq, round_trip, sum());
    let checked = if_(
        bin(P::BitAnd, small(acc()), small(k())),
        if_(fits, tag(sum()), add(acc(), k())),
        add(acc(), k()),
    );
    let big = |w: i64| E::BigIntLit {
        neg: false,
        words: vec![w as u64],
    };
    let mut fs = support();
    let mut calls: Vec<Call> = Vec::new();
    let mut want = Vec::new();
    // The first loop leaves the immediates after two iterations; the second never does.
    for (name, step, start) in [
        ("x_checked", checked, TWO62 - 10),
        ("x_tagged", tag(sum()), 5),
    ] {
        fs.push(func(
            name,
            false,
            &[("n", T::Scalar), ("k", T::Unknown), ("acc", T::Unknown)],
            T::Unknown,
            if_(
                bin(P::Eq, v("n"), int(0)),
                acc(),
                jump(name, vec![bin(P::Sub, v("n"), int(1)), k(), step]),
            ),
        ));
        for n in [0, 1, 2, 5, 40, 100] {
            let e = format!("e_{name}_{n}");
            fs.push(entry(
                &e,
                &["n"],
                bin(
                    P::Eq,
                    app(name, vec![v("n"), big(7), big(start)]),
                    big(start + 7 * n),
                ),
            ));
            calls.push((e, vec![n]));
            want.push(1);
        }
    }
    assert_eq!(check("exact", &module(fs), &calls, Some(want)), (0, 0));
}

#[test]
fn adr0171_i2_register_moves_happen_at_once() {
    use mimoid::mssa::plan_simd_moves;
    let cases: [&[(u8, u8)]; 5] = [
        &[(0, 1), (1, 0)],
        &[(0, 1), (1, 2), (2, 0)],
        &[(1, 0), (2, 1), (3, 2)],
        &[(0, 1), (1, 0), (2, 3), (3, 2), (4, 0)],
        &[(5, 5), (0, 5), (1, 5)],
    ];
    for moves in cases {
        let mut regs: Vec<u8> = (0..8).collect();
        for (dst, src) in plan_simd_moves(moves, 7) {
            regs[usize::from(dst)] = regs[usize::from(src)];
        }
        for &(dst, src) in moves {
            assert_eq!(regs[usize::from(dst)], src, "{moves:?}");
        }
    }
}

/// xorshift64*: a fixed-seed generator, so failures reproduce.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<X: Clone>(&mut self, xs: &[X]) -> X {
        xs[usize::try_from(self.below(xs.len() as u64)).expect("index")].clone()
    }
}

const EDGE_INTS: [i64; 16] = [
    0,
    1,
    -1,
    7,
    -13,
    100,
    255,
    256,
    TWO62 - 1,
    TWO62,
    -TWO62,
    -TWO62 - 1,
    i64::MAX,
    i64::MIN,
    0x1234_5678_9ABC,
    -300,
];

fn expr(r: &mut Rng, depth: u32, leaves: &[E], mul: bool) -> E {
    if depth == 0 || r.chance(25) {
        return if r.chance(25) {
            int(r.pick(&[
                0,
                1,
                2,
                3,
                5,
                100,
                127,
                200,
                255,
                300,
                -1,
                -7,
                TWO62 - 3,
                TWO62,
            ]))
        } else {
            r.pick(leaves)
        };
    }
    let mut ops = vec![P::Add, P::Add, P::Sub, P::BitAnd, P::BitOr, P::BitXor];
    if mul {
        ops.push(P::Mul);
    }
    let op = r.pick(&ops);
    let a = expr(r, depth - 1, leaves, mul);
    let b = expr(r, depth - 1, leaves, mul);
    bin(op, a, b)
}

const RED_OPS: [P; 5] = [P::Add, P::Add, P::BitAnd, P::BitOr, P::BitXor];

/// One generated loop `g{id}` and its scalar entry `e{id}`, with its calls.
fn generate(r: &mut Rng, id: usize, fs: &mut Vec<FrontendFunc>, calls: &mut Vec<Call>) {
    let g = format!("g{id}");
    let e = format!("e{id}");
    let kind = r.below(10);
    if kind < 4 {
        integer_loop(r, &g, &e, fs, calls);
    } else {
        memory_loop(r, kind >= 7, &g, &e, fs, calls);
        // Elements that are not integers, in a loop of their own.
        if kind == 4 {
            object_loop(r, &format!("h{id}"), &format!("k{id}"), fs, calls);
        }
    }
}

fn integer_loop(r: &mut Rng, g: &str, e: &str, fs: &mut Vec<FrontendFunc>, calls: &mut Vec<Call>) {
    let up = r.chance(50);
    let t = r.pick(&[T::Scalar, T::Unknown]);
    let two = r.chance(40);
    let step = if up { P::Add } else { P::Sub };
    let next = bin(step, v("i"), int(1));
    let header = r.chance(20);
    let mut leaves = vec![v("i"), v("i"), next.clone(), v("k")];
    if header {
        leaves.push(v("m"));
    }
    let red = |r: &mut Rng, acc: &str, other: &str| {
        let mut leaves = leaves.clone();
        if two && r.chance(15) {
            leaves.push(v(other));
        }
        let val = expr(r, 3, &leaves, true);
        let op = r.pick(&RED_OPS);
        if r.chance(50) {
            bin(op, v(acc), val)
        } else {
            bin(op, val, v(acc))
        }
    };
    let ra = red(r, "a", "b");
    let rb = if two { red(r, "b", "a") } else { v("b") };
    let again = jump(g, vec![next.clone(), v("n"), v("k"), ra, rb]);
    let done = add(bin(P::Mul, v("a"), int(31)), v("b"));
    let test = match (up, r.chance(50)) {
        (true, _) => if_(bin(P::Lt, v("i"), v("n")), again, done),
        (false, true) => if_(bin(P::Eq, v("i"), int(0)), done, again),
        (false, false) => if_(bin(P::Gt, v("i"), int(0)), again, done),
    };
    let body = if header {
        let_("m", expr(r, 2, &[v("i"), v("k")], true), test)
    } else {
        test
    };
    fs.push(func(
        g,
        r.chance(50),
        &[("i", t), ("n", t), ("k", t), ("a", t), ("b", t)],
        t,
        body,
    ));
    let ps = ["i", "n", "k", "a", "b"];
    fs.push(entry(e, &ps, app(g, ps.iter().map(|p| v(p)).collect())));
    for trips in [0, 1, 2, 3, 4, 5, 7, 8, 9, 13, 16, 17, 40] {
        let (i, n) = if up {
            let start = r.pick(&[0, 1, 5, -3, i64::MAX - trips, TWO62 - 5, -TWO62 - 2]);
            (start, start.saturating_add(trips))
        } else {
            (trips, 0)
        };
        let args = vec![
            i,
            n,
            r.pick(&EDGE_INTS),
            r.pick(&EDGE_INTS),
            r.pick(&EDGE_INTS),
        ];
        calls.push((e.to_owned(), args));
    }
    if up {
        calls.push((e.to_owned(), vec![3, i64::MIN, 1, 2, 3]));
    }
}

/// Copies an array with one string or array among integers, over another such array.
fn object_loop(r: &mut Rng, g: &str, e: &str, fs: &mut Vec<FrontendFunc>, calls: &mut Vec<Call>) {
    let copy = prim(P::ArraySet, vec![v("d"), v("i"), v("x")]);
    let mut body = jump(
        g,
        vec![
            v("d"),
            v("s"),
            v("u"),
            add(v("i"), int(1)),
            v("n"),
            bin(r.pick(&RED_OPS), v("a"), v("y")),
        ],
    );
    if r.chance(50) {
        let set = prim(P::ArraySet, vec![v("u"), v("i"), v("a")]);
        body = let_("_t", set, body);
    }
    let body = let_(
        "x",
        bin(P::ArrayGet, v("s"), v("i")),
        let_(
            "y",
            bin(P::ArrayGet, v("u"), v("i")),
            let_("_s", copy, body),
        ),
    );
    let (array, t) = (T::HeapPtr, T::Scalar);
    fs.push(func(
        g,
        r.chance(50),
        &[
            ("d", array),
            ("s", array),
            ("u", array),
            ("i", t),
            ("n", t),
            ("a", t),
        ],
        t,
        if_(bin(P::Lt, v("i"), v("n")), body, v("a")),
    ));
    let text = prim(
        P::Append,
        vec![E::StrLit("he".to_owned()), E::StrLit("llo".to_owned())],
    );
    let (object, size) = match r.below(3) {
        0 => (text, prim(P::StrLen, vec![v("o")])),
        1 => (
            prim(P::ArrayNew, vec![int(3), int(7)]),
            bin(P::ArrayGet, v("o"), int(1)),
        ),
        _ => (
            prim(P::ArrayNew, vec![int(2), text]),
            prim(P::StrLen, vec![bin(P::ArrayGet, v("o"), int(1))]),
        ),
    };
    let put = |array: &str, at: &str, val: E, body: E| {
        let set = prim(P::ArraySet, vec![v(array), v(at), val]);
        let inside = bin(P::Lt, v(at), v("len"));
        let_(
            &format!("_{array}_{at}"),
            if_(inside, let_("_p", set, int(0)), int(0)),
            body,
        )
    };
    let copied = if_(
        bin(P::Lt, v("at"), v("from")),
        int(0),
        if_(
            bin(P::Lt, v("at"), v("to")),
            let_("o", bin(P::ArrayGet, v("d"), v("at")), size),
            int(0),
        ),
    );
    let hash = |array: &str, h: E| app("hash_a", vec![v(array), int(0), v("len"), h]);
    // Integers replace the objects before the arrays are summed up.
    let sum = put(
        "d",
        "at",
        int(1),
        put("d", "at2", int(2), hash("d", hash("u", v("r")))),
    );
    let run = let_(
        "a",
        app(g, vec![v("d"), v("s"), v("u"), v("from"), v("to"), int(5)]),
        let_("r", add(bin(P::Mul, v("a"), int(31)), copied), sum),
    );
    let fill = |base: i64| [int(base), int(3), int(-1), int(0)];
    let run = put("s", "at", object.clone(), put("d", "at2", object, run));
    fs.push(entry(
        e,
        &["len", "from", "to", "at", "at2"],
        with_buffer(
            false,
            "s",
            v("len"),
            fill(1),
            with_buffer(
                false,
                "u",
                v("len"),
                fill(4),
                with_buffer(false, "d", v("len"), fill(9), run),
            ),
        ),
    ));
    for len in [0i64, 1, 2, 3, 4, 5, 8, 9, 13, 16, 17, 33] {
        for _ in 0..2 {
            let mut any = || r.below(len.max(1).cast_unsigned()).cast_signed();
            let (at, at2) = (any(), any());
            let (from, to) = (r.pick(&[0, 0, 0, 1, 3]), len - r.pick(&[0, 0, 0, 1]));
            calls.push((e.to_owned(), vec![len, from, to, at, at2]));
        }
    }
}

fn memory_loop(
    r: &mut Rng,
    bytes: bool,
    g: &str,
    e: &str,
    fs: &mut Vec<FrontendFunc>,
    calls: &mut Vec<Call>,
) {
    let (get, set, ty, hash) = if bytes {
        (P::BytesGet, P::BytesSet, T::Bytes, "hash_b")
    } else {
        (P::ArrayGet, P::ArraySet, T::HeapPtr, "hash_a")
    };
    let t = r.pick(&[T::Scalar, T::Scalar, T::Unknown]);
    let mut leaves = vec![v("x"), v("x"), v("y"), v("k")];
    if !bytes || r.chance(10) {
        leaves.push(v("i"));
    }
    let store = r.chance(65);
    let reduce = !store || r.chance(30);
    let depth = u32::try_from(r.below(3)).expect("depth");
    let red = if reduce {
        let val = expr(r, depth, &leaves, !bytes);
        bin(r.pick(&RED_OPS), v("a"), val)
    } else {
        v("a")
    };
    let mut body = jump(
        g,
        vec![
            v("d"),
            v("s"),
            v("u"),
            v("w"),
            add(v("i"), int(1)),
            v("n"),
            v("k"),
            red,
        ],
    );
    if store {
        let depth = u32::try_from(r.below(4)).expect("depth");
        let mul = !bytes || r.chance(10);
        let val = expr(r, depth, &leaves, mul);
        body = let_("_s", prim(set, vec![v("d"), v("i"), val]), body);
        if r.chance(20) {
            let val = expr(r, 1, &leaves, false);
            let into = r.pick(&["d", "w", "w"]);
            body = let_("_t", prim(set, vec![v(into), v("i"), val]), body);
        }
    }
    let body = let_(
        "x",
        bin(get, v("s"), v("i")),
        let_("y", bin(get, v("u"), v("i")), body),
    );
    fs.push(func(
        g,
        r.chance(50),
        &[
            ("d", ty),
            ("s", ty),
            ("u", ty),
            ("w", ty),
            ("i", t),
            ("n", t),
            ("k", t),
            ("a", t),
        ],
        t,
        if_(bin(P::Lt, v("i"), v("n")), body, v("a")),
    ));
    // The buffers hold `len` elements; the loop runs over `from..to`, which may exceed them.
    let (src, dst) = r.pick(&[("s", "d"), ("s", "d"), ("s", "d"), ("d", "d")]);
    let specials = |r: &mut Rng| {
        [
            int(r.pick(&[0, 1, -4, 90, 250, TWO62 - 20])),
            int(r.pick(&[0, 1, 3, 7, -2])),
            v("at"),
            v("odd"),
        ]
    };
    let quiet = |r: &mut Rng| [int(r.pick(&[0, 11, -5])), int(2), int(-1), int(0)];
    let (fs_, fu, fd) = (
        specials(r),
        quiet(r),
        if r.chance(50) { specials(r) } else { quiet(r) },
    );
    let run = let_(
        "r",
        app(
            g,
            vec![
                v(dst),
                v(src),
                v("u"),
                v("w"),
                v("from"),
                v("to"),
                v("k"),
                bin(P::BitXor, v("k"), int(5)),
            ],
        ),
        app(
            hash,
            vec![
                v("w"),
                int(0),
                v("len"),
                app(hash, vec![v("d"), int(0), v("len"), v("r")]),
            ],
        ),
    );
    fs.push(entry(
        e,
        &["len", "from", "to", "at", "odd", "k"],
        with_buffer(
            bytes,
            "s",
            v("len"),
            fs_,
            with_buffer(
                bytes,
                "u",
                v("len"),
                fu,
                with_buffer(
                    bytes,
                    "d",
                    v("len"),
                    fd,
                    with_buffer(bytes, "w", v("len"), quiet(r), run),
                ),
            ),
        ),
    ));
    let lens: &[i64] = if bytes {
        &[0, 1, 15, 16, 17, 31, 32, 33, 48, 65, 100]
    } else {
        &[0, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17, 33]
    };
    for &len in lens {
        for _ in 0..2 {
            let from = r.pick(&[0, 0, 0, 1, 3, -1]);
            let to = r.pick(&[len, len, len, len - 1, len + 2]);
            let any = r.below(len.max(1).cast_unsigned()).cast_signed();
            let at = r.pick(&[-1, 0, 1, len - 1, any, any]);
            let args = vec![len, from, to, at, r.pick(&EDGE_INTS), r.pick(&EDGE_INTS)];
            calls.push((e.to_owned(), args));
        }
    }
}

#[test]
fn adr0171_i1_i7_generated_loops_match_scalar() {
    let batches = std::env::var("MIMOID_SIMD_BATCHES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3u64);
    let (mut loops, mut total, mut w128, mut w256) = (0, 0, 0, 0);
    for batch in 0..batches {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (batch << 32 | 1));
        let mut fs = support();
        let mut calls = Vec::new();
        for id in 0..200 {
            generate(&mut r, id, &mut fs, &mut calls);
        }
        let (a, b) = check(&format!("gen{batch}"), &module(fs), &calls, None);
        loops += 200;
        total += calls.len();
        w128 += a;
        w256 += b;
    }
    eprintln!("generated: {loops} loops, {total} calls, vectorized w128={w128} w256={w256}");
    eprintln!("ran on: {:?}", Runner::available());
    // A pass that declines everything would also match; the floors are below the measured shares.
    assert!(
        w128 * 100 >= loops * 70,
        "only {w128} of {loops} vectorized"
    );
    assert!(
        w256 * 100 >= loops * 70,
        "only {w256} of {loops} vectorized"
    );
}

#[test]
fn adr0171_i5_loop_without_splats_checks_avx2() {
    let copy = mem_loop("copy", true, Some(v("x")), v("acc"));
    let main = entry(
        "e_copy",
        &["n"],
        with_buffer(
            true,
            "a",
            v("n"),
            [int(1), int(1), int(-1), int(0)],
            app("copy", vec![v("a"), v("a"), int(0), v("n"), int(0), int(0)]),
        ),
    );
    let mut fs = support();
    fs.extend([copy, main]);
    let out = compile(&module(fs), TargetTriple::X86_64UnknownLinuxGnu, Mode::Simd);
    assert_eq!(out.stats.vectorized_loops, 1);
    assert!(out.artifact.windows(2).any(|w| w == [0x0F, 0xA2]), "cpuid");
}

/// What keeps a short loop as fast as without the vector loop: a small function for WebAssembly
/// engines to inline, with a hint, and a scalar loop that starts a cache line on x86_64.
/// The size of every function body in the code section.
fn wasm_code_sizes(wasm: &[u8]) -> Vec<usize> {
    fn number(wasm: &[u8], at: &mut usize) -> usize {
        let (mut value, mut shift) = (0, 0);
        loop {
            let byte = wasm[*at];
            *at += 1;
            value |= usize::from(byte & 0x7F) << shift;
            shift += 7;
            if byte < 0x80 {
                return value;
            }
        }
    }
    let mut at = 8;
    while at < wasm.len() {
        let id = wasm[at];
        at += 1;
        let len = number(wasm, &mut at);
        if id != 10 {
            at += len;
            continue;
        }
        return (0..number(wasm, &mut at))
            .map(|_| {
                let size = number(wasm, &mut at);
                at += size;
                size
            })
            .collect();
    }
    Vec::new()
}

#[test]
fn adr0171_short_loops_keep_their_speed() {
    let mut fs = support();
    fs.extend([
        down("sum", false, T::Scalar, add(v("acc"), v("n"))),
        mem_loop("bytes_sum", true, None, add(v("acc"), v("x"))),
        mem_loop("copy", true, Some(v("x")), v("acc")),
        entry("e_sum", &["n"], app("sum", vec![v("n"), int(0)])),
    ]);
    for name in ["bytes_sum", "copy"] {
        fs.push(entry(
            &format!("e_{name}"),
            &["n"],
            with_buffer(
                true,
                "a",
                v("n"),
                [int(1), int(1), int(-1), int(0)],
                app(name, vec![v("a"), v("a"), int(0), v("n"), int(0), int(0)]),
            ),
        ));
    }
    fs.push(entry("main", &[], app("e_sum", vec![int(10)])));
    let m = module(fs);

    let hints = |wasm: &[u8]| {
        let name = b"metadata.code.branch_hint";
        let at = wasm.windows(name.len()).position(|w| w == name)?;
        Some(wasm[at + name.len()])
    };
    let mut wasm_ir: Option<String> = None;
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
    ] {
        let compile = |mode| {
            let options = CompileOptions {
                emit: EmitKind::Exe,
                symbol_prefix: None,
                ..options(target, mode)
            };
            compile_frontend_core(&m, &options).unwrap_or_else(|e| panic!("{target:?}: {e:?}"))
        };
        let wasm = compile(Mode::Simd);
        assert_eq!(wasm.stats.vectorized_loops, 3, "{target:?}");
        let ir = wasm_ir.get_or_insert_with(|| wasm.mssa_ir.clone());
        assert!(*ir == wasm.mssa_ir, "{target:?} has other loops");
        assert_eq!(hints(&wasm.wasm), Some(3), "{target:?}");
        for name in ["sum", "bytes_sum", "copy"] {
            assert!(wasm.mssa_ir.contains(&format!("__mimoid_simd_{name}(")));
        }
        let scalar = compile(Mode::Scalar);
        assert_eq!(hints(&scalar.wasm), None, "{target:?}");
        // V8 weighs the bytes of a function against those of its caller before it inlines it.
        // The vector loops follow the other functions, except for the start function of WASI.
        if target != TargetTriple::Wasm32UnknownUnknown {
            continue;
        }
        let (sizes, limits) = (wasm_code_sizes(&wasm.wasm), wasm_code_sizes(&scalar.wasm));
        assert_eq!(sizes.len(), limits.len() + 3, "{target:?}");
        for (i, (size, limit)) in sizes.iter().zip(&limits).enumerate() {
            assert!(
                *size <= limit + 12,
                "{target:?}: function {i} takes {size} bytes instead of {limit}"
            );
        }
    }

    let text_align = |object: &[u8]| {
        let word = |at: usize| u64::from_le_bytes(object[at..at + 8].try_into().expect("8 bytes"));
        word(word(40) as usize + 64 + 48)
    };
    let target = TargetTriple::X86_64UnknownLinuxGnu;
    let simd = compile(&m, target, Mode::Simd);
    assert_eq!(text_align(object(&simd.artifact)), 64);
    let scalar = compile(&m, target, Mode::Scalar);
    assert_eq!(text_align(object(&scalar.artifact)), 16);
}

/// Calls a function with the Win64 convention and reports xmm6-xmm15 before and after.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const WIN64_PROBE: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
int64_t probe(void *fn, const int64_t *args, const void *before, void *after);
#define EACH(X) X(6, 0) X(7, 16) X(8, 32) X(9, 48) X(10, 64) X(11, 80) X(12, 96) X(13, 112) X(14, 128) X(15, 144)
#define KEEP(r, at) "movups %xmm" #r ", 48+" #at "(%rsp)\n"
#define FILL(r, at) "movups " #at "(%r8), %xmm" #r "\n"
#define SEEN(r, at) "movups %xmm" #r ", " #at "(%rbx)\n"
#define BACK(r, at) "movups 48+" #at "(%rsp), %xmm" #r "\n"
__asm__(".globl probe\nprobe:\n"
        "pushq %rbx\nsubq $208, %rsp\n" EACH(KEEP) EACH(FILL)
        "movq %r9, %rbx\nmovq %rcx, %rax\nmovq (%rdx), %rcx\nmovq 16(%rdx), %r8\nmovq 8(%rdx), %rdx\ncallq *%rax\n"
        EACH(SEEN) EACH(BACK) "addq $208, %rsp\npopq %rbx\nretq\n");
"#;

/// Checks that every `vmovdqu` to or from the frame stays inside it. Windows may overwrite what
/// lies below the stack pointer.
fn assert_no_store_below_frame(object: &[u8]) {
    let imm = |at: usize| i32::from_le_bytes(object[at..at + 4].try_into().expect("four bytes"));
    let (mut frame, mut accesses) = (0, 0);
    for at in 0..object.len() - 8 {
        // push rbp; mov rbp, rsp; sub rsp, imm32
        if object[at..].starts_with(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x81, 0xEC]) {
            frame = imm(at + 7);
        }
        // VEX.66/F3.0F 6F/7F [rbp + disp32]
        let short = object[at] == 0xC5 && matches!(object[at + 2], 0x6F | 0x7F);
        if short && matches!(object[at + 1] & 3, 1 | 2) && object[at + 3] & 0xC7 == 0x85 {
            let disp = imm(at + 4);
            assert!(
                (-frame..0).contains(&disp),
                "rbp{disp} in a frame of {frame}"
            );
            accesses += 1;
        }
    }
    assert!(accesses > 0, "no vector register is saved");
}

#[test]
fn adr0171_i6_windows_keeps_callee_saved_xmm() {
    let fill = || [int(1), int(3), int(-1), int(0)];
    let mut fs = support();
    fs.push(down("sum", false, T::Scalar, add(v("acc"), v("n"))));
    fs.push(entry("e_sum", &["n"], app("sum", vec![v("n"), int(0)])));
    let stored = bin(P::BitXor, add(v("x"), v("k")), v("i"));
    fs.push(mem_loop("map", false, Some(stored), add(v("acc"), v("x"))));
    fs.push(mem_loop("sum_a", false, None, add(v("acc"), v("x"))));
    let args = |a: &str, acc: E| vec![v("d"), v(a), int(0), v("n"), int(5), acc];
    let mapped = app("sum_a", args("d", app("map", args("a", int(0)))));
    fs.push(entry(
        "e_map",
        &["n"],
        with_buffer(
            false,
            "d",
            v("n"),
            fill(),
            with_buffer(false, "a", v("n"), fill(), mapped),
        ),
    ));
    let mut calls: Vec<Call> = Vec::new();
    let mut want = Vec::new();
    for n in [0i64, 1, 3, 4, 7, 8, 9, 12, 16, 33, 1000] {
        calls.push(("e_sum".to_owned(), vec![n]));
        want.push(Some(n * (n + 1) / 2));
        calls.push(("e_map".to_owned(), vec![n]));
        want.push(Some((0..n).map(|i| 3 * i + 1 + ((3 * i + 6) ^ i)).sum()));
    }
    let m = module(fs);
    let metered = Mode::Metered {
        simd: true,
        exact: false,
    };
    for mode in [Mode::Simd, metered] {
        let out = compile(&m, TargetTriple::X86_64PcWindowsMsvc, mode);
        assert_eq!(out.stats.vectorized_loops, 3);
        // vmovdqu [rbp + disp32], xmm6 and back
        for op in [0x7F, 0x6F] {
            let access = [0xC5, 0xFA, op, 0xB5];
            assert!(out.artifact.windows(4).any(|w| w == access), "{op:#x}");
        }
        let object = object(&out.artifact);
        assert_no_store_below_frame(object);
        // Running out of fuel leaves the vector loops halfway, which must also restore xmm6-xmm15.
        let mut calls = calls.clone();
        let mut want = want.clone();
        if mode.metered() {
            for fuel in [40, 200, 700, 1500] {
                for (name, args, result) in [
                    ("__mimoid_reset_heap", vec![], None),
                    ("__mimoid_set_limits", vec![fuel, 0, 0], None),
                    ("e_map", vec![1000], None),
                    ("__mimoid_last_error", vec![], Some(1)),
                ] {
                    calls.push((name.to_owned(), args));
                    want.push(result);
                }
            }
        }
        let check = |got: Vec<i64>| {
            let want: Vec<i64> = want
                .iter()
                .zip(&got)
                .map(|(w, g)| w.unwrap_or(*g))
                .collect();
            assert_same(&format!("win64 {mode:?}"), &calls, &got, &want);
        };
        let dir = temp_dir("win64");
        if let Ok(runner) = std::env::var("MIMOID_SIMD_WIN64_RUNNER") {
            check(run_x86(&dir, &runner, object, &calls));
        }
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            check(run_win64_probe(&dir, object, &calls));
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
fn run_win64_probe(dir: &std::path::Path, obj: &[u8], calls: &[Call]) -> Vec<i64> {
    let mut c = WIN64_PROBE.to_owned();
    for name in calls.iter().map(|c| &c.0).collect::<BTreeSet<_>>() {
        let _ = writeln!(c, "extern int64_t mimoid_{name}();");
    }
    c.push_str("static const struct { void *f; int64_t a[3]; } calls[] = {\n");
    for (name, args) in calls {
        let args: String = args.iter().map(|a| format!("{a},")).collect();
        let _ = writeln!(c, "{{(void *)mimoid_{name}, {{{args}0}}}},");
    }
    c.push_str(
        r#"};
int main(void) {
  uint64_t before[20], after[20];
  for (int i = 0; i < 20; i++) before[i] = 0x9E3779B97F4A7C15ull * (i + 1);
  for (unsigned i = 0; i < sizeof calls / sizeof *calls; i++) {
    int64_t r = probe(calls[i].f, calls[i].a, before, after);
    if (memcmp(before, after, sizeof before)) { fprintf(stderr, "call %u changed xmm6-xmm15\n", i); return 1; }
    printf("%lld\n", (long long)r);
  }
  return 0;
}
"#,
    );
    fs::write(dir.join("m.o"), obj).expect("write");
    fs::write(dir.join("d.c"), c).expect("write");
    let exe = link(dir, "-O1");
    parse_results(&run_checked(&mut Command::new(&exe), ""), calls)
}
