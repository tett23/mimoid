//! Shared E2E execution helper verifying both Wasm32 (`node`) and native host executables.

use crate::cli::compile_to_host_native_exe_with_options;
use crate::peghs::CstNode;
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple, WasmStackMode,
    compile_frontend_core, link_frontend_modules,
};
use std::fs;
use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static E2E_SEQ: AtomicUsize = AtomicUsize::new(0);

/// How to build a program, how long its wasm may run, and how much memory it may use: `memory_mib`
/// limits the process, and `heap_bytes` the heap, which the program counts itself.
#[derive(Clone, Copy)]
struct RunOptions {
    optimize: bool,
    wasm_limit: Option<Duration>,
    memory_mib: Option<u64>,
    heap_bytes: Option<u64>,
}

impl RunOptions {
    fn limits(&self) -> ResourceLimits {
        match self.heap_bytes {
            None => ResourceLimits::default(),
            // The limit of the heap needs the metering.
            Some(_) => ResourceLimits {
                metering: MeteringMode::Aggregated,
                default_step_limit: 1 << 40,
                heap_limit_bytes: self.heap_bytes,
                ..ResourceLimits::default()
            },
        }
    }
}

const OPTIMIZED: RunOptions = RunOptions {
    optimize: true,
    wasm_limit: None,
    memory_mib: None,
    heap_bytes: None,
};

/// The memory of a program that asks for lengths that no value can have (ADR 0258).
const LIMITED: RunOptions = RunOptions {
    optimize: true,
    wasm_limit: Some(Duration::from_secs(60)),
    memory_mib: Some(1024),
    heap_bytes: None,
};

/// Compile `mods` (linked in order with `mods[0]` holding `mimoid_entry`) to both
/// `wasm32-unknown-unknown` (executed via `node`) and host native executable (`cc`-linked),
/// and assert both produce `expected_stdout`.
pub fn assert_e2e_wasm_and_native(mods: &[FrontendCoreModule], expected_stdout: &str) {
    assert_stdout(mods, expected_stdout, OPTIMIZED);
}

/// Like [`assert_e2e_wasm_and_native`], run both without and with optimisation (root ADR 0174).
/// A value read after its release can make the wasm loop forever, so Node.js is stopped after
/// 60 seconds and the test fails.
pub fn assert_e2e_without_and_with_optimization(
    mods: &[FrontendCoreModule],
    expected_stdout: &str,
) {
    for optimize in [false, true] {
        let options = RunOptions {
            optimize,
            wasm_limit: Some(Duration::from_secs(60)),
            memory_mib: None,
            heap_bytes: None,
        };
        assert_stdout(mods, expected_stdout, options);
    }
}

fn assert_stdout(mods: &[FrontendCoreModule], expected_stdout: &str, options: RunOptions) {
    let optimize = options.optimize;
    let (wasm_stdout, native_stdout) = stdouts(mods, false, options);
    let wasm_stdout = String::from_utf8(wasm_stdout).expect("utf8 wasm stdout");
    let native_stdout = String::from_utf8(native_stdout).expect("utf8 native stdout");
    assert_eq!(
        wasm_stdout, expected_stdout,
        "Wasm32 stdout mismatch (optimize={optimize})"
    );
    assert_eq!(
        native_stdout, expected_stdout,
        "Native stdout mismatch (optimize={optimize})"
    );
}

/// Like [`assert_e2e_wasm_and_native`], comparing the raw stdout bytes, which need not be
/// UTF-8 (ADR 0059).
pub fn assert_e2e_wasm_and_native_bytes(mods: &[FrontendCoreModule], expected_stdout: &[u8]) {
    let (wasm_stdout, native_stdout) = stdouts(mods, true, OPTIMIZED);
    assert_eq!(wasm_stdout, expected_stdout, "Wasm32 stdout mismatch");
    assert_eq!(native_stdout, expected_stdout, "Native stdout mismatch");
}

/// Compile `mods` (linked in order with `mods[0]` holding `mimoid_entry`) to both
/// `wasm32-unknown-unknown` (executed via `node`) and host native executable (`cc`-linked),
/// and assert both exit non-zero and include `expected_msg_substr` in stderr/stdout.
pub fn assert_e2e_wasm_and_native_traps(mods: &[FrontendCoreModule], expected_msg_substr: &str) {
    let (wasm_res, native_res) = run_wasm_and_native_outputs(mods, false, OPTIMIZED);
    assert!(
        !wasm_res.status.success(),
        "expected Wasm32 to trap, but it succeeded with stdout={}",
        String::from_utf8_lossy(&wasm_res.stdout)
    );
    let wasm_combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&wasm_res.stdout),
        String::from_utf8_lossy(&wasm_res.stderr)
    );
    assert!(
        wasm_combined.contains(expected_msg_substr),
        "Wasm32 trap output missing `{expected_msg_substr}`: {wasm_combined}"
    );
    assert!(
        !native_res.status.success(),
        "expected Native to trap, but it succeeded with stdout={}",
        String::from_utf8_lossy(&native_res.stdout)
    );
    let native_combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&native_res.stdout),
        String::from_utf8_lossy(&native_res.stderr)
    );
    assert!(
        native_combined.contains(expected_msg_substr),
        "Native trap output missing `{expected_msg_substr}`: {native_combined}"
    );
}

/// Assert that `mods` stop with a failure that no handler catches after writing exactly
/// `expected_stdout`, on Wasm32 and natively, without and with optimisation (ADR 0259).
pub fn assert_e2e_stops_after(mods: &[FrontendCoreModule], expected_stdout: &str) {
    for optimize in [false, true] {
        let options = RunOptions {
            optimize,
            wasm_limit: Some(Duration::from_secs(60)),
            memory_mib: None,
            heap_bytes: None,
        };
        let (wasm, native) = run_wasm_and_native_outputs(mods, false, options);
        for (target, out) in [("Wasm32", wasm), ("Native", native)] {
            let what = format!("{target} optimize={optimize}: {out:?}");
            assert!(!out.status.success(), "{what}");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                expected_stdout,
                "{what}"
            );
            // A native executable reports the failure (ADR 0234).
            if target == "Native" {
                let stderr = String::from_utf8_lossy(&out.stderr);
                assert_eq!(out.status.code(), Some(70), "{what}");
                assert!(stderr.starts_with("mimoid: runtime error "), "{what}");
            }
        }
    }
}

/// Assert that `mods` write exactly `expected_stdout` and `expected_stderr` and then end with
/// `status`, on Wasm32 and natively, without and with optimisation.
pub fn assert_e2e_ends_with(
    mods: &[FrontendCoreModule],
    expected_stdout: &str,
    expected_stderr: &str,
    status: i32,
) {
    for optimize in [false, true] {
        let options = RunOptions {
            optimize,
            wasm_limit: Some(Duration::from_secs(60)),
            memory_mib: None,
            heap_bytes: None,
        };
        let (wasm, native) = run_wasm_and_native_outputs(mods, false, options);
        for (target, out) in [("Wasm32", wasm), ("Native", native)] {
            let ended = (
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
                out.status.code(),
            );
            let expected = (expected_stdout.into(), expected_stderr.into(), Some(status));
            assert_eq!(ended, expected, "{target} optimize={optimize}");
        }
    }
}

/// Like [`assert_e2e_wasm_and_native`], with at most 1 GiB of memory (ADR 0258).
pub fn assert_e2e_in_limited_memory(mods: &[FrontendCoreModule], expected_stdout: &str) {
    assert_stdout(mods, expected_stdout, LIMITED);
}

/// Run `mods` on Wasm32 and natively, without and with optimisation, with a heap of at most
/// `heap_bytes`, and return how each ended.
#[must_use]
pub fn outputs_in_limited_heap(mods: &[FrontendCoreModule], heap_bytes: u64) -> Vec<Output> {
    [false, true]
        .into_iter()
        .flat_map(|optimize| {
            let options = RunOptions {
                optimize,
                wasm_limit: Some(Duration::from_secs(60)),
                memory_mib: None,
                heap_bytes: Some(heap_bytes),
            };
            <[Output; 2]>::from(run_wasm_and_native_outputs(mods, false, options))
        })
        .collect()
}

/// Assert that `mods`, with at most 1 GiB of memory, write exactly `expected_stdout` and then stop
/// with failure 4, "out of memory", by themselves (ADR 0258).
pub fn assert_e2e_runs_out_of_memory(mods: &[FrontendCoreModule], expected_stdout: &str) {
    let (wasm, native) = run_wasm_and_native_outputs(mods, false, LIMITED);
    let trapped = String::from_utf8_lossy(&wasm.stderr).contains("RuntimeError: unreachable");
    assert!(!wasm.status.success() && trapped, "Wasm32: {wasm:?}");
    // A native executable reports the failure (ADR 0234).
    assert_eq!(native.status.code(), Some(70), "Native: {native:?}");
    assert_eq!(
        String::from_utf8_lossy(&native.stderr),
        "mimoid: runtime error 4: out of memory\n"
    );
    for (target, out) in [("Wasm32", wasm), ("Native", native)] {
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expected_stdout,
            "{target}: {out:?}"
        );
    }
}

/// Run `mods` on Wasm32 and natively, with optimisation, and return how both ended.
#[must_use]
pub fn outputs_wasm_and_native(mods: &[FrontendCoreModule]) -> [Output; 2] {
    let (wasm, native) = run_wasm_and_native_outputs(mods, false, OPTIMIZED);
    [wasm, native]
}

/// Run `mods` on Wasm32 and natively; return both stdouts. With `raw_bytes`, the Wasm host
/// writes string bytes as they are instead of decoding them as UTF-8.
pub fn run_wasm_and_native(mods: &[FrontendCoreModule], raw_bytes: bool) -> (Vec<u8>, Vec<u8>) {
    stdouts(mods, raw_bytes, OPTIMIZED)
}

fn stdouts(
    mods: &[FrontendCoreModule],
    raw_bytes: bool,
    options: RunOptions,
) -> (Vec<u8>, Vec<u8>) {
    let (wasm_res, native_res) = run_wasm_and_native_outputs(mods, raw_bytes, options);
    assert!(
        wasm_res.status.success(),
        "node wasm execution failed: stderr={}",
        String::from_utf8_lossy(&wasm_res.stderr)
    );
    assert!(
        native_res.status.success(),
        "native execution failed: status={}, stdout={}, stderr={}",
        native_res.status,
        String::from_utf8_lossy(&native_res.stdout),
        String::from_utf8_lossy(&native_res.stderr)
    );
    (wasm_res.stdout, native_res.stdout)
}

fn run_wasm_and_native_outputs(
    mods: &[FrontendCoreModule],
    raw_bytes: bool,
    options: RunOptions,
) -> (std::process::Output, std::process::Output) {
    on_compile_stack(|| compile_and_run(mods, raw_bytes, options))
}

/// Runs `f` on a thread with the stack the CLI gives the compiler, which recurses on deep
/// expressions. Linking clones the expressions, one call per nested `Cons`, outside the thread
/// `compile_frontend_core` starts: 2,048 of them, the most a Haskell string literal has (ADR
/// 0219), need 4.6 MB in a debug build, and the thread of a test has 2 MB.
fn on_compile_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, f)
            .expect("spawn e2e thread")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// The default options, with the frames of deep evaluation on the heap when the environment
/// variable `MIMOID_TEST_WASM_SUSPEND_LIMIT` gives a limit (ADR 0301).
#[must_use]
pub fn wasm_stack_options() -> CompileOptions {
    let mut options = CompileOptions::default();
    if let Ok(limit) = std::env::var("MIMOID_TEST_WASM_SUSPEND_LIMIT") {
        options.wasm_stack = WasmStackMode::Heap;
        options.wasm_suspend.limit = limit.parse().expect("a number as the limit");
    }
    options
}

fn compile_and_run(
    mods: &[FrontendCoreModule],
    raw_bytes: bool,
    options: RunOptions,
) -> (std::process::Output, std::process::Output) {
    let linked = if mods.len() == 1 {
        mods[0].clone()
    } else {
        link_frontend_modules(mods).expect("link frontend modules")
    };

    let seq = E2E_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("mimoid_e2e_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create e2e temp dir");

    let wasm_out = compile_frontend_core(
        &linked,
        &CompileOptions {
            optimize: options.optimize,
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            limits: options.limits(),
            ..wasm_stack_options()
        },
    )
    .expect("compile to wasm32-unknown-unknown");

    let wasm_path = tmp.join("mod.wasm");
    let js_path = tmp.join("run.mjs");
    fs::write(&wasm_path, &wasm_out.artifact).expect("write wasm");
    let wasm_lit = format!("{:?}", wasm_path.to_string_lossy());
    let decode = if raw_bytes {
        "new Uint8Array(mem.buffer, p + 16, len).slice()"
    } else {
        "dec.decode(new Uint8Array(mem.buffer, p + 16, len))"
    };
    let js_src = format!(
        r#"import fs from 'node:fs';
const bytes = fs.readFileSync({wasm_lit});
let mem = null;
const dec = new TextDecoder('utf-8');
function readStr(ptrBig) {{
  const p = Number(ptrBig & 0xffffffffn);
  if (!p) return "";
  const dv = new DataView(mem.buffer);
  const len = dv.getUint32(p + 8, true);
  return {decode};
}}
const imports = {{
  golem_host: {{
    rt_monotonic_now() {{ return process.hrtime.bigint(); }},
    rt_realtime_now() {{ return BigInt(Date.now()) * 1000000n; }},
    rt_putstr(sPtr) {{
      process.stdout.write(readStr(sPtr));
      return 0n;
    }},
    rt_does_file_exist(_pPtr) {{
      return 0n;
    }},
    rt_path_is_symlink(_pPtr) {{
      return -3n;
    }},
    rt_file_size(_pPtr) {{
      return -3n;
    }},
    rt_read_file_into(_pPtr, _bPtr, _maxLen) {{
      return -3n;
    }},
    rt_hget_some_into(fdBig, _bPtr, _maxLen) {{
      return Number(fdBig) === 0 ? 0n : -10n;
    }},
    rt_hput_bytes(fdBig, bPtr, lenBig) {{
      const fd = Number(fdBig);
      if (fd !== 1 && fd !== 2) return fd === 0 ? -10n : -9n;
      const len = Number(lenBig);
      if (len <= 0) return 0n;
      const p = Number(bPtr & 0xffffffffn);
      if (!p) return -1n;
      const dv = new DataView(mem.buffer);
      const bufLen = dv.getUint32(p + 8, true);
      const chunk = new Uint8Array(mem.buffer, p + 16, Math.min(len, bufLen));
      if (fd === 1) process.stdout.write(chunk);
      else process.stderr.write(chunk);
      return 0n;
    }}
  }}
}};
const {{ instance }} = await WebAssembly.instantiate(bytes, imports);
mem = instance.exports.memory;
const rc = instance.exports['mimoid_entry']();
if ((typeof rc === 'bigint' && rc !== 0n) || (typeof rc === 'number' && rc !== 0)) {{
  process.exit(Number(rc));
}}
"#
    );
    fs::write(&js_path, js_src).expect("write run.mjs");
    let mut node = match options.memory_mib {
        Some(mib) => crate::memory_limit::node(mib),
        None => Command::new("node"),
    };
    node.arg(&js_path);
    let wasm_res = match options.wasm_limit {
        Some(limit) => output_within(&mut node, limit),
        None => node.output().expect("spawn node for wasm verification"),
    };

    let native_target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    };
    let native_exe = tmp.join("native_bin");
    let native_options = CompileOptions {
        optimize: options.optimize,
        target: native_target,
        limits: options.limits(),
        ..CompileOptions::default()
    };
    compile_to_host_native_exe_with_options(&linked, &native_options, &native_exe)
        .expect("compile host native exe");
    let mut native = match options.memory_mib {
        Some(mib) => crate::memory_limit::command(&native_exe, mib),
        None => Command::new(&native_exe),
    };
    let native_res = crate::busy_exe::output(&mut native);
    let _ = fs::remove_dir_all(&tmp);
    (wasm_res, native_res)
}

/// `cmd.output()`, which stops the process and panics when it runs longer than `limit`.
fn output_within(cmd: &mut Command, limit: Duration) -> Output {
    fn read_all(pipe: Option<impl Read>) -> Vec<u8> {
        let mut bytes = Vec::new();
        pipe.expect("piped output")
            .read_to_end(&mut bytes)
            .expect("read output");
        bytes
    }

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn {cmd:?}: {err:?}"));
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        let stdout = scope.spawn(|| read_all(stdout));
        let stderr = scope.spawn(|| read_all(stderr));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("poll child") {
                break Some(status);
            }
            if start.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let stdout = stdout.join().expect("read stdout");
        let stderr = stderr.join().expect("read stderr");
        let Some(status) = status else {
            panic!(
                "{cmd:?} did not finish within {limit:?}\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&stdout),
                String::from_utf8_lossy(&stderr)
            );
        };
        Output {
            status,
            stdout,
            stderr,
        }
    })
}

/// Runs a `wasm32-wasip1` module, which writes through `golem_host`.
const RUN_WASIP1: &str = r#"
import fs from 'node:fs';
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  (imports[from] ??= {})[name] = () => { throw new Error(`${from}.${name}`); };
}
let memory;
// A program that writes nothing imports nothing.
imports.golem_host ??= {};
imports.golem_host.rt_putstr = (ptr) => {
  const at = Number(ptr & 0xffffffffn);
  if (at) {
    const len = new DataView(memory.buffer).getUint32(at + 8, true);
    process.stdout.write(new Uint8Array(memory.buffer, at + 16, len).slice());
  }
  return 0n;
};
imports.golem_host.rt_hput_bytes = (fd, ptr, len) => {
  const at = Number(ptr & 0xffffffffn) + 16;
  fs.writeSync(Number(fd), new Uint8Array(memory.buffer, at, Number(len)).slice());
  return 0n;
};
// A failure of the runtime writes its message and exits (ADR 0170).
const wasi = imports.wasi_snapshot_preview1 ?? {};
if (wasi.fd_write) {
  wasi.fd_write = (fd, iovs, count, written) => {
    const view = new DataView(memory.buffer);
    let total = 0;
    for (let i = 0; i < count; i++) {
      const at = view.getUint32(iovs + 8 * i, true);
      const len = view.getUint32(iovs + 8 * i + 4, true);
      fs.writeSync(fd, new Uint8Array(memory.buffer, at, len).slice());
      total += len;
    }
    view.setUint32(written, total, true);
    return 0;
  };
}
if (wasi.proc_exit) wasi.proc_exit = (code) => process.exit(code);
const { exports } = new WebAssembly.Instance(module, imports);
memory = exports.memory;
exports[process.argv[3]]();
"#;

fn run_wasip1(mods: &[FrontendCoreModule], entry: &str) -> std::process::Output {
    let options = CompileOptions {
        optimize: true,
        target: TargetTriple::Wasm32Wasip1,
        ..wasm_stack_options()
    };
    let out = on_compile_stack(|| {
        let linked = link_frontend_modules(mods).expect("link");
        compile_frontend_core(&linked, &options).expect("compile to wasm32-wasip1")
    });
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("test").replace("::", "_");
    let dir = std::env::temp_dir().join(format!("mimoid_{name}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("main.wasm"), &out.artifact).expect("write wasm");
    fs::write(dir.join("run.mjs"), RUN_WASIP1).expect("write run.mjs");
    let run = Command::new("node")
        .arg(dir.join("run.mjs"))
        .arg(dir.join("main.wasm"))
        .arg(entry)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    run
}

/// Compiles for `wasm32-wasip1` with optimization, runs the entry function `_start` under
/// Node, and returns how it ended.
#[must_use]
pub fn output_wasip1_start(mods: &[FrontendCoreModule]) -> Output {
    run_wasip1(mods, "_start")
}

/// Compiles for `wasm32-wasip1` with optimization, runs the entry function `_start` under
/// Node, and checks that it writes `expected_stdout` and exits with 0 (ADR 0196).
pub fn assert_wasip1_start(mods: &[FrontendCoreModule], expected_stdout: &str) {
    let run = run_wasip1(mods, "_start");
    assert!(run.status.success(), "wasm32-wasip1: {run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), expected_stdout);
    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
}

/// Compiles for `wasm32-wasip1` with optimization, runs the module under Node, and compares
/// its output.
pub fn assert_wasip1(mods: &[FrontendCoreModule], expected_stdout: &str) {
    let run = run_wasip1(mods, "mimoid_entry");
    assert!(
        run.status.success(),
        "wasm32-wasip1: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8(run.stdout).expect("utf8");
    assert_eq!(stdout, expected_stdout, "wasm32-wasip1");
}

/// Compiles for `wasm32-wasip1` with optimization, runs the module under Node, and checks that
/// it stops with the exit code 70 after writing `message` and a newline to the standard error.
pub fn assert_wasip1_fails(mods: &[FrontendCoreModule], message: &str) {
    let run = run_wasip1(mods, "mimoid_entry");
    assert_eq!(run.status.code(), Some(70), "wasm32-wasip1: {run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(stderr, format!("{message}\n"), "wasm32-wasip1");
}

/// The raw string literals (`r#"..."#`, any number of `#`) of a Rust test file, in order.
pub fn raw_string_literals(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("r#") {
        let after = &rest[at + 1..];
        let hashes = after.len() - after.trim_start_matches('#').len();
        let body = &after[hashes..];
        let Some(body) = body.strip_prefix('"') else {
            rest = &rest[at + 2..];
            continue;
        };
        let close = format!("\"{}", "#".repeat(hashes));
        let Some(end) = body.find(&close) else { break };
        out.push(&body[..end]);
        rest = &body[end + close.len()..];
    }
    out
}

/// FNV-1a, 64 bits: a stable fingerprint of a source or a CST dump.
pub fn fnv1a64(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `<source hash> <CST hash>` lines for the raw string literals of `test_file` that parse.
/// The CST hash covers the whole tree, every rule and token, at any depth.
pub fn cst_snapshot(parse: fn(&str) -> Result<CstNode, String>, test_file: &str) -> String {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, || {
                raw_string_literals(test_file)
                    .into_iter()
                    .filter_map(|src| {
                        parse(src).ok().map(|cst| {
                            let tree = cst.debug_tree(usize::MAX);
                            format!("{:016x} {:016x}\n", fnv1a64(src), fnv1a64(&tree))
                        })
                    })
                    .collect()
            })
            .expect("spawn cst snapshot thread")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// ADR 0060 I3: every source recorded in `snapshot` (before a grammar change) is still a raw
/// string literal of `test_file` and keeps its CST. A source added to `test_file` after the
/// recording is not in `snapshot` and is not checked; a recorded source that is gone (removed,
/// or changed, which changes its hash) fails. On a mismatch, the message carries the current
/// snapshot.
pub fn assert_cst_snapshot(
    parse: fn(&str) -> Result<CstNode, String>,
    test_file: &str,
    snapshot: &str,
) {
    let now = cst_snapshot(parse, test_file);
    assert!(
        !snapshot.trim().is_empty(),
        "empty snapshot; current:\n{now}"
    );
    let current: std::collections::BTreeMap<&str, &str> =
        now.lines().filter_map(|l| l.split_once(' ')).collect();
    for line in snapshot.lines().filter(|l| !l.trim().is_empty()) {
        let (src, cst) = line.split_once(' ').unwrap_or((line, ""));
        match current.get(src) {
            Some(c) => assert_eq!(
                *c, cst,
                "CST snapshot changed for source {src}; current:\n{now}"
            ),
            None => panic!("recorded source {src} is no longer in the test file; current:\n{now}"),
        }
    }
}

/// Stack, in MiB, of the Node.js `Worker` that [`run_wasm_in_worker`] runs a program in
/// (ADR 0182).
pub const WORKER_STACK_SIZE_MB: u32 = 1024;

/// Runs `mimoid_entry` of a `wasm32-unknown-unknown` program under Node.js inside a `Worker`
/// whose `resourceLimits.stackSizeMb` is [`WORKER_STACK_SIZE_MB`] (ADR 0182). An exception in
/// the `Worker` writes its message to stderr and ends the process with exit code `1`.
/// `files` maps the names the program reads (`rt_file_size`, `rt_read_file_into`) to files.
pub fn run_wasm_in_worker(wasm: &[u8], files: &[(&str, &std::path::Path)]) -> std::process::Output {
    run_wasm_with_files(wasm, files, Some(WORKER_STACK_SIZE_MB))
}

/// Like [`run_wasm_in_worker`], on the main thread with the default stack of Node.js.
pub fn run_wasm_on_main_thread(
    wasm: &[u8],
    files: &[(&str, &std::path::Path)],
) -> std::process::Output {
    run_wasm_with_files(wasm, files, None)
}

fn run_wasm_with_files(
    wasm: &[u8],
    files: &[(&str, &std::path::Path)],
    worker_stack_mb: Option<u32>,
) -> std::process::Output {
    let seq = E2E_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("mimoid_wasm_run_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create wasm run temp dir");
    let wasm_path = tmp.join("mod.wasm");
    let js_path = tmp.join("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let files_js: Vec<String> = files
        .iter()
        .map(|(name, path)| format!("{:?}: {:?}", name, path.to_string_lossy()))
        .collect();
    let js_src = WASM_FILES_RUNNER_JS
        .replace(
            "__WASM_PATH__",
            &format!("{:?}", wasm_path.to_string_lossy()),
        )
        .replace("__FILES__", &format!("{{{}}}", files_js.join(", ")))
        .replace(
            "__STACK_MB__",
            &worker_stack_mb.map_or_else(|| "0".to_owned(), |mb| mb.to_string()),
        );
    fs::write(&js_path, js_src).expect("write run.mjs");
    let out = Command::new("node")
        .arg(&js_path)
        .output()
        .expect("spawn node for wasm run");
    let _ = fs::remove_dir_all(&tmp);
    out
}

/// Node.js runner of [`run_wasm_with_files`]. With a nonzero stack, the main thread starts
/// this module again as a `Worker` with that stack and waits for it.
const WASM_FILES_RUNNER_JS: &str = r#"import fs from 'node:fs';
import { Worker, isMainThread } from 'node:worker_threads';
const STACK_MB = __STACK_MB__;
if (isMainThread && STACK_MB > 0) {
  const worker = new Worker(new URL(import.meta.url), {
    resourceLimits: { stackSizeMb: STACK_MB },
  });
  worker.on('error', (e) => {
    process.stderr.write(String(e && e.stack ? e.stack : e) + '\n');
    process.exitCode = 1;
  });
  worker.on('exit', (code) => {
    if (code !== 0 && !process.exitCode) process.exitCode = code;
  });
} else {
  const files = __FILES__;
  const bytes = fs.readFileSync(__WASM_PATH__);
  let mem = null;
  const dec = new TextDecoder('utf-8');
  const strBytes = (ptrBig) => {
    const p = Number(ptrBig & 0xffffffffn);
    if (!p) return new Uint8Array(0);
    const len = new DataView(mem.buffer).getUint32(p + 8, true);
    return new Uint8Array(mem.buffer, p + 16, len);
  };
  const readStr = (ptrBig) => dec.decode(strBytes(ptrBig));
  const lookup = (pPtr) => {
    const name = readStr(pPtr);
    return Object.prototype.hasOwnProperty.call(files, name) ? files[name] : null;
  };
  const imports = {
    golem_host: {
      rt_monotonic_now() { return process.hrtime.bigint(); },
      rt_realtime_now() { return BigInt(Date.now()) * 1000000n; },
      rt_putstr(sPtr) { process.stdout.write(readStr(sPtr)); return 0n; },
      rt_does_file_exist(pPtr) { return lookup(pPtr) === null ? 0n : 1n; },
      rt_path_is_symlink(_pPtr) { return 0n; },
      rt_file_size(pPtr) {
        const path = lookup(pPtr);
        return path === null ? -1n : BigInt(fs.statSync(path).size);
      },
      rt_read_file_into(pPtr, bPtr, maxLen) {
        const path = lookup(pPtr);
        if (path === null) return -1n;
        const data = fs.readFileSync(path);
        const b = Number(bPtr & 0xffffffffn);
        if (!b) return -1n;
        const bufLen = new DataView(mem.buffer).getUint32(b + 8, true);
        const n = Math.max(0, Math.min(Number(maxLen), bufLen, data.length));
        new Uint8Array(mem.buffer, b + 16, n).set(data.subarray(0, n));
        return BigInt(n);
      },
      rt_hget_some_into(fdBig, _bPtr, _maxLen) { return Number(fdBig) === 0 ? 0n : -10n; },
      rt_hput_bytes(fdBig, bPtr, lenBig) {
        const fd = Number(fdBig);
        if (fd !== 1 && fd !== 2) return fd === 0 ? -10n : -9n;
        const chunk = strBytes(bPtr).slice(0, Math.max(0, Number(lenBig)));
        if (fd === 1) process.stdout.write(chunk); else process.stderr.write(chunk);
        return 0n;
      },
    },
  };
  const { instance } = await WebAssembly.instantiate(bytes, imports);
  mem = instance.exports.memory;
  const rc = instance.exports['mimoid_entry']();
  if ((typeof rc === 'bigint' && rc !== 0n) || (typeof rc === 'number' && rc !== 0)) {
    process.exitCode = Number(rc);
  }
}
"#;
